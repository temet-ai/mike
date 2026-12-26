use crate::store::persistence::dossier_repo::DossierPersist as _;
use std::collections::HashSet;
use std::ops::ControlFlow;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::broadcast;
use tokio::time::{Instant, sleep_until};
use tokio_util::sync::CancellationToken;

use super::ask_again::{self, Hourly};
use super::asking::Asking;
use super::build::{BUILDER_VERSION, BuildConfig, BuildReport, build_sessions};
use super::settle_check::SettleCheck;
use crate::circuit_breaker::CircuitBreaker;
use crate::features_settings::meta_dossier::{
    BACKSTOP_INTERVAL_SECS_KEY, BACKSTOP_LOOKBACK_HOURS_KEY, BATCH_SESSIONS_KEY,
    DEFAULT_BACKSTOP_INTERVAL_SECS, DEFAULT_BACKSTOP_LOOKBACK_HOURS, DEFAULT_BATCH_SESSIONS,
    DEFAULT_FLUSH_INTERVAL_MS, DEFAULT_SESSION_SETTLE_MINUTES, FLUSH_INTERVAL_MS_KEY,
    MAX_BACKSTOP_INTERVAL_SECS, SESSION_SETTLE_MINUTES_KEY,
};
use crate::llm::decisions::env::DecisionEnv;
use crate::mike_state::InForce;
use crate::state::AppState;
use crate::steerer::fleet::interjection_backfill::Tally;
use crate::store::models::ProxyEvent;
use crate::store::persistence::turn_facts::CandidateWindow;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "dossier_builder",
    Cadence::Event {
        backstop: Some(Duration::from_secs(600)),
    },
);

const WAITING_EVERY: Duration = Duration::from_secs(60);

const BREAKER_THRESHOLD: u32 = 5;
const BREAKER_COOLDOWN_BASE: Duration = Duration::from_secs(30);
const BREAKER_COOLDOWN_MAX: Duration = Duration::from_secs(600);

pub struct DossierWorkerDeps {
    pub base: Option<crate::base_state::BaseState>,
    pub persist: PersistHandle,
    pub toggles: InForce,
    pub shutdown: CancellationToken,
}

pub fn spawn_dossier_builder(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("dossier builder: no persistence, not spawning");
        return;
    };
    let rx = state.event_tx.subscribe();
    let deps = DossierWorkerDeps {
        base: Some(state.base.clone()),
        persist,
        toggles: state.in_force.clone(),
        shutdown: state.shutdown(),
    };
    state.tracker.spawn(async move {
        run_dossier_builder(rx, deps).await;
    });
    tracing::info!("dossier builder: spawned");
}

struct BuilderLoop {
    deps: DossierWorkerDeps,
    runtime: DossierRuntime,
    breaker: CircuitBreaker,
    pending_turns: HashSet<i64>,
    flush_at: Option<Instant>,
    backstop_at: Instant,
    settle_check: SettleCheck,
    asking_again: Hourly,
    asking_record: WorkerRecord,
    record: WorkerRecord,
}

impl BuilderLoop {
    async fn start(deps: DossierWorkerDeps) -> Self {
        let runtime = DossierRuntime::read(&deps.persist, DossierRuntime::default()).await;
        let backstop_at = Instant::now() + runtime.backstop_interval;
        let record = crate::worker_state::record(Some(&deps.persist), WORKER).await;
        let asking_record =
            crate::worker_state::record(Some(&deps.persist), ask_again::WORKER).await;
        Self {
            deps,
            runtime,
            breaker: CircuitBreaker::new(
                BREAKER_THRESHOLD,
                BREAKER_COOLDOWN_BASE,
                BREAKER_COOLDOWN_MAX,
            ),
            pending_turns: HashSet::new(),
            flush_at: None,
            backstop_at,
            settle_check: SettleCheck::default(),
            asking_again: Hourly::first_at(backstop_at),
            asking_record,
            record,
        }
    }

    fn enabled(&self) -> bool {
        self.deps.toggles.toggles().dossier_builder
    }

    fn on_event(&mut self, event: ProxyEvent) {
        if let ProxyEvent::OperatorTurnClosed { closed_turn_id, .. } = event {
            self.pending_turns.insert(closed_turn_id);
            self.flush_at
                .get_or_insert_with(|| Instant::now() + self.runtime.flush_interval);
        }
    }

    fn next_deadline(&self) -> Instant {
        [self.flush_at, self.settle_check.due()]
            .into_iter()
            .flatten()
            .fold(self.backstop_at.min(self.asking_again.due()), Instant::min)
    }

    fn settle(&self) -> Duration {
        self.runtime.settle.to_std().unwrap_or_default()
    }

    async fn run_due(&mut self) {
        let now = Instant::now();
        if self.flush_at.is_some_and(|flush| flush <= now) {
            self.flush_at = None;
            self.flush().await;
        }
        let settled = self.settle_check.take_due(now, self.settle());
        if settled || self.backstop_at <= now {
            self.backstop().await;
            self.backstop_at = Instant::now() + self.runtime.backstop_interval;
        }
        if self.asking_again.take_due(now) {
            self.ask_again().await;
        }
    }

    fn decisions(&self) -> Option<DecisionEnv> {
        self.deps.base.as_ref()?.decision_env()
    }

    async fn ask_again(&mut self) {
        let Some(env) = self.decisions() else {
            let on = self.deps.toggles.toggles().decisions;
            let why = if on { Skip::NoClient } else { Skip::ToggleOff };
            self.asking_record.skipped(why);
            return;
        };
        let admitted = self
            .deps
            .persist
            .worker_role_admission(&ask_again::ROLE, ask_again::EVERY)
            .await;
        if let Err(refusal) = admitted {
            self.asking_record.refused(refusal);
            return;
        }
        self.asking_record.started();
        let done = self.ask_for_what_is_open(&env).await;
        let ran = |empty| Ran::scheduled(empty, DueReason::Scheduled);
        match done {
            Ok(asking) => {
                if asking == Asking::Nobody {
                    self.deps
                        .persist
                        .give_role_back_unanswered(&ask_again::ROLE)
                        .await;
                }
                self.asking_record
                    .ran(ran(asking != Asking::Answered))
                    .await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "dossier builder: asking again failed");
                self.asking_record.failed(&e.to_string(), ran(false)).await;
            }
        }
    }

    async fn ask_for_what_is_open(&mut self, env: &DecisionEnv) -> Result<Asking, PersistError> {
        let now = Utc::now();
        let kinds = ask_again::interjection_kinds(env, now).await?;
        log_kinds(kinds);
        let heard = match kinds {
            Tally {
                classified: 1.., ..
            } => Asking::Answered,
            Tally {
                nobody_answers: true,
                ..
            } => Asking::Nobody,
            _ => Asking::Unheard,
        };
        if kinds.nobody_answers || !self.enabled() {
            return Ok(heard);
        }
        let sessions = ask_again::undecided_sessions(env, self.runtime.lookback, now).await?;
        let built = self.build_while_somebody_answers(&sessions).await;
        Ok(if heard == Asking::Answered {
            heard
        } else {
            built
        })
    }

    async fn build_while_somebody_answers(&mut self, sessions: &[i64]) -> Asking {
        let mut answered = false;
        let mut rest = sessions;
        while !rest.is_empty() {
            let size = if answered { self.batch_size() } else { 1 };
            let (now, later) = rest.split_at(size.min(rest.len()));
            match self.build(now).await {
                Asking::Nobody if answered => return Asking::Answered,
                Asking::Nobody => return Asking::Nobody,
                Asking::Answered => answered = true,
                Asking::Unheard => {}
            }
            rest = later;
        }
        if answered {
            Asking::Answered
        } else {
            Asking::Unheard
        }
    }

    async fn flush(&mut self) {
        let turns: Vec<i64> = self.pending_turns.drain().collect();
        if turns.is_empty() {
            return;
        }
        if !self.enabled() {
            self.record.skipped(Skip::ToggleOff);
            return;
        }
        self.record.started();
        match self.deps.persist.dossier().sessions_for_turns(&turns).await {
            Ok(sessions) => {
                self.build_in_batches(&sessions).await;
                self.settle_check.note_build(Instant::now(), self.settle());
                self.ran(sessions.is_empty()).await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "dossier builder: session lookup failed");
                self.failed(&e).await;
            }
        }
    }

    async fn backstop(&mut self) {
        self.runtime = DossierRuntime::read(&self.deps.persist, self.runtime).await;
        if !self.enabled() {
            self.record.skipped(Skip::ToggleOff);
            return;
        }
        self.record.started();
        let now = Utc::now();
        let window = CandidateWindow {
            lookback_from: now - self.runtime.lookback,
            settled_before: now - self.runtime.settle,
            limit: self.runtime.batch_sessions,
        };
        match self
            .deps
            .persist
            .dossier()
            .find_turn_facts_candidates(BUILDER_VERSION, window)
            .await
        {
            Ok(sessions) => {
                self.build_in_batches(&sessions).await;
                self.ran(sessions.is_empty()).await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "dossier builder: backstop query failed");
                self.failed(&e).await;
            }
        }
    }

    async fn ran(&self, empty: bool) {
        self.record
            .ran(Ran::scheduled(empty, DueReason::Scheduled))
            .await;
    }

    async fn failed(&self, error: &PersistError) {
        self.record
            .failed(
                &error.to_string(),
                Ran::scheduled(false, DueReason::Scheduled),
            )
            .await;
    }

    async fn build_in_batches(&mut self, sessions: &[i64]) {
        for chunk in sessions.chunks(self.batch_size()) {
            self.build(chunk).await;
        }
    }

    fn batch_size(&self) -> usize {
        usize::try_from(self.runtime.batch_sessions.max(1)).unwrap_or(1)
    }

    async fn build(&mut self, sessions: &[i64]) -> Asking {
        if self.breaker.should_skip(Instant::now().into_std()) {
            self.record.skipped(Skip::BreakerOpen);
            tracing::debug!("dossier builder: circuit open, leaving sessions to the backstop");
            return Asking::Nobody;
        }
        let now = Utc::now();
        let cfg = BuildConfig {
            finish_checks_since: crate::finish_checks::closed_lately(now),
            settle: self.runtime.settle,
            decisions: self.decisions(),
        };
        let outcome = build_sessions(&self.deps.persist, sessions, now, &cfg).await;
        self.breaker
            .record(outcome.is_ok(), Instant::now().into_std());
        log_outcome(sessions.len(), &outcome);
        outcome.map_or(Asking::Unheard, |report| report.asking)
    }
}

fn log_kinds(tally: Tally) {
    if tally.found > 0 {
        tracing::info!(
            asked = tally.found,
            filled = tally.classified,
            "dossier builder: asked again for the kind of interjections"
        );
    }
}

fn log_outcome(sessions: usize, outcome: &Result<BuildReport, PersistError>) {
    match outcome {
        Ok(report) => log_built(sessions, report),
        Err(e) => tracing::warn!(error = %e, "dossier builder: batch failed"),
    }
}

fn log_built(sessions: usize, report: &BuildReport) {
    tracing::debug!(
        sessions,
        inserted = report.inserted,
        updated = report.updated,
        reclassified = report.reclassified,
        skipped_stale = report.skipped_stale,
        "dossier builder: batch built"
    );
}

pub async fn build_for_claimed_turns(
    persist: &PersistHandle,
    turn_ids: &[i64],
) -> Result<BuildReport, PersistError> {
    if turn_ids.is_empty() || !persist.dossier().dossier_builder_enabled().await? {
        return Ok(BuildReport::default());
    }
    let sessions = persist.dossier().sessions_for_turns(turn_ids).await?;
    build_sessions_now(persist, &sessions).await
}

pub async fn build_for_sessions(
    persist: &PersistHandle,
    session_ids: &[i64],
) -> Result<BuildReport, PersistError> {
    if session_ids.is_empty() || !persist.dossier().dossier_builder_enabled().await? {
        return Ok(BuildReport::default());
    }
    build_sessions_now(persist, session_ids).await
}

async fn build_sessions_now(
    persist: &PersistHandle,
    session_ids: &[i64],
) -> Result<BuildReport, PersistError> {
    let runtime = DossierRuntime::read(persist, DossierRuntime::default()).await;
    let now = Utc::now();
    let cfg = BuildConfig {
        settle: runtime.settle,
        decisions: None,
        finish_checks_since: crate::finish_checks::closed_lately(now),
    };
    build_sessions(persist, session_ids, now, &cfg).await
}

fn handle_received(
    worker: &mut BuilderLoop,
    received: Result<ProxyEvent, broadcast::error::RecvError>,
) -> ControlFlow<()> {
    match received {
        Ok(event) => {
            worker.on_event(event);
            ControlFlow::Continue(())
        }
        Err(broadcast::error::RecvError::Lagged(skipped)) => {
            tracing::warn!(skipped, "dossier builder: broadcast lagged");
            ControlFlow::Continue(())
        }
        Err(broadcast::error::RecvError::Closed) => ControlFlow::Break(()),
    }
}

async fn worker_tick(
    worker: &mut BuilderLoop,
    rx: &mut broadcast::Receiver<ProxyEvent>,
) -> ControlFlow<()> {
    let deadline = worker.next_deadline();
    tokio::select! {
        biased;
        () = worker.deps.shutdown.cancelled() => ControlFlow::Break(()),
        received = rx.recv() => handle_received(worker, received),
        () = sleep_until(deadline) => {
            worker.run_due().await;
            ControlFlow::Continue(())
        }
        () = tokio::time::sleep(WAITING_EVERY) => {
            worker.record.waiting();
            ControlFlow::Continue(())
        }
    }
}

pub async fn run_dossier_builder(mut rx: broadcast::Receiver<ProxyEvent>, deps: DossierWorkerDeps) {
    let mut worker = BuilderLoop::start(deps).await;
    while worker_tick(&mut worker, &mut rx).await.is_continue() {}
    tracing::info!("dossier builder: stopped");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DossierRuntime {
    pub flush_interval: Duration,
    pub batch_sessions: i64,
    pub backstop_interval: Duration,
    pub lookback: chrono::Duration,
    pub settle: chrono::Duration,
}

fn positive(value: Option<serde_json::Value>, fallback: i64) -> i64 {
    value
        .and_then(|value| value.as_i64())
        .filter(|value| *value > 0)
        .unwrap_or(fallback)
}

async fn read_int(persist: &PersistHandle, key: &str, fallback: i64) -> i64 {
    match persist.setting_value(key).await {
        Ok(value) => positive(value, fallback),
        Err(e) => {
            tracing::warn!(key, error = %e, "dossier builder: setting read failed, using the previous value");
            fallback
        }
    }
}

fn seconds(value: i64) -> Duration {
    Duration::from_secs(u64::try_from(value).unwrap_or(1))
}

fn millis(value: i64) -> Duration {
    Duration::from_millis(u64::try_from(value).unwrap_or(1))
}

impl Default for DossierRuntime {
    fn default() -> Self {
        Self {
            flush_interval: millis(DEFAULT_FLUSH_INTERVAL_MS),
            batch_sessions: DEFAULT_BATCH_SESSIONS,
            backstop_interval: seconds(DEFAULT_BACKSTOP_INTERVAL_SECS),
            lookback: chrono::Duration::hours(DEFAULT_BACKSTOP_LOOKBACK_HOURS),
            settle: chrono::Duration::minutes(DEFAULT_SESSION_SETTLE_MINUTES),
        }
    }
}

impl DossierRuntime {
    pub async fn read(persist: &PersistHandle, previous: DossierRuntime) -> DossierRuntime {
        let flush_ms = read_int(
            persist,
            FLUSH_INTERVAL_MS_KEY,
            i64::try_from(previous.flush_interval.as_millis()).unwrap_or(DEFAULT_FLUSH_INTERVAL_MS),
        )
        .await;
        let batch = read_int(persist, BATCH_SESSIONS_KEY, previous.batch_sessions).await;
        let backstop_secs = read_int(
            persist,
            BACKSTOP_INTERVAL_SECS_KEY,
            i64::try_from(previous.backstop_interval.as_secs())
                .unwrap_or(DEFAULT_BACKSTOP_INTERVAL_SECS),
        )
        .await;
        let lookback_hours = read_int(
            persist,
            BACKSTOP_LOOKBACK_HOURS_KEY,
            previous.lookback.num_hours(),
        )
        .await;
        let settle_minutes = read_int(
            persist,
            SESSION_SETTLE_MINUTES_KEY,
            previous.settle.num_minutes(),
        )
        .await;
        DossierRuntime {
            flush_interval: millis(flush_ms),
            batch_sessions: batch,
            backstop_interval: seconds(backstop_secs.min(MAX_BACKSTOP_INTERVAL_SECS)),
            lookback: chrono::Duration::hours(lookback_hours),
            settle: chrono::Duration::minutes(settle_minutes),
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
