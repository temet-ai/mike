use crate::store::persistence::web_repo::WebPersist as _;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::mike_state::InForce;
use crate::state::AppState;
use crate::store::models::ProxyEvent;
use crate::store::persistence::PersistError;
use crate::store::persistence::wright::{CheckRow, RecordedRun};
use crate::worker_state::{DueReason, Ran, Skip, WorkerRecord, WorkerSpec};
use crate::wright::{Cadence, CheckOutcome};

pub(crate) mod bounded;
pub(crate) mod catalogue;
pub(crate) mod counters;
pub(crate) mod forks;
pub(crate) mod logs;
pub(crate) mod logs_collect;
pub(crate) mod logs_jev;
pub(crate) mod logs_text;

#[cfg(test)]
mod catalogue_tests;
#[cfg(test)]
mod checks_tests;
#[cfg(test)]
mod corrections_without_result_tests;
#[cfg(test)]
mod decisions_health_tests;
#[cfg(test)]
mod fixtures_tests;
#[cfg(test)]
mod forks_tests;
#[cfg(test)]
mod idle_polls_tests;
#[cfg(test)]
mod logs_collect_tests;
#[cfg(test)]
mod logs_tests;
#[cfg(test)]
mod logs_text_tests;
#[cfg(test)]
mod mcp_tool_errors_tests;
#[cfg(test)]
mod problems_tests;
#[cfg(test)]
mod query_text_tests;
#[cfg(test)]
mod reads_outpace_writes_tests;
#[cfg(test)]
mod repeated_messages_tests;
#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod scheduled_job_checks_tests;
#[cfg(test)]
pub(crate) mod scoped_work_tests;
#[cfg(test)]
mod wright_state_checks_tests;

pub(crate) use catalogue::{WatchContext, run_check};

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::WRIGHT_WATCH;
const TICK: Duration = Duration::from_secs(5 * 60);
const EVENT_DEBOUNCE: Duration = Duration::from_secs(30);
pub(crate) const TOGGLE_POLL: Duration = Duration::from_secs(15);
pub const WORKER: WorkerSpec =
    WorkerSpec::new("wright_watch", crate::worker_state::Cadence::Every(TICK)).role(LEASE_ROLE);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pass {
    Event,
    Regular,
}

pub(crate) fn daily_pass_due(last: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    last.is_none_or(|last| last.date_naive() < now.date_naive())
}

fn log_not_spawned(reason: &str) {
    tracing::debug!(reason, "wright: not spawning");
}

fn log_spawned() {
    tracing::info!(tick_secs = TICK.as_secs(), "wright: watch worker spawned");
}

fn log_toggled(enabled: bool) {
    tracing::info!(enabled, "wright: feature toggle changed");
}

pub fn spawn_wright_worker(state: &AppState) {
    let Some(persist) = state.persist().cloned() else {
        return log_not_spawned("no persistence");
    };
    let ctx = WatchContext {
        persist,
        log_dir: state.config().log_dir.clone(),
        machine: None,
        repo_root: None,
    };
    let toggles = state.in_force.clone();
    let events = state.event_tx.subscribe();
    state
        .tracker
        .spawn(run(ctx, toggles, events, state.shutdown()));
    log_spawned();
}

fn wants(event: &Result<ProxyEvent, RecvError>) -> bool {
    matches!(
        event,
        Ok(ProxyEvent::ResponseError { .. }) | Err(RecvError::Lagged(_))
    )
}

async fn next_event(events: &mut Option<Receiver<ProxyEvent>>) -> Result<ProxyEvent, RecvError> {
    match events {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn run(
    mut ctx: WatchContext,
    toggles: InForce,
    events: Receiver<ProxyEvent>,
    shutdown: CancellationToken,
) {
    ctx.machine = ctx.persist.host_machine();
    ctx.repo_root = logs_collect::discover_root().await;
    let record = crate::worker_state::record(Some(&ctx.persist), WORKER).await;
    let schedule = Schedule::new(events);
    watch(schedule, &toggles, &record, &shutdown, |kind| {
        pass(&ctx, kind, &record)
    })
    .await;
}

async fn watch<F, Fut>(
    mut schedule: Schedule,
    toggles: &InForce,
    record: &WorkerRecord,
    shutdown: &CancellationToken,
    mut pass: F,
) where
    F: FnMut(Pass) -> Fut,
    Fut: Future<Output = ()>,
{
    let mut enabled = toggles.toggles().wright;
    loop {
        let now_enabled = toggles.toggles().wright;
        if now_enabled != enabled {
            log_toggled(now_enabled);
            schedule.restart(now_enabled);
            enabled = now_enabled;
        }
        let wake = schedule.wake(enabled);
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return,
            () = tokio::time::sleep_until(wake) => {}
            event = next_event(&mut schedule.events) => {
                schedule.note(&event);
                continue;
            }
        }
        if !enabled {
            schedule.checked_off();
            record.skipped(Skip::ToggleOff);
            continue;
        }
        if let Some(kind) = schedule.due(Instant::now()) {
            pass(kind).await;
        }
    }
}

struct Schedule {
    events: Option<Receiver<ProxyEvent>>,
    next_regular: Instant,
    event_due: Option<Instant>,
    off_check: Instant,
}

impl Schedule {
    fn new(events: Receiver<ProxyEvent>) -> Self {
        let now = Instant::now();
        Self {
            events: Some(events),
            next_regular: now,
            event_due: None,
            off_check: now,
        }
    }

    pub(crate) fn wake(&self, enabled: bool) -> Instant {
        if !enabled {
            return self.off_check;
        }
        let toggle_check = Instant::now() + TOGGLE_POLL;
        self.event_due
            .map_or(self.next_regular, |due| due.min(self.next_regular))
            .min(toggle_check)
    }

    pub(crate) fn restart(&mut self, enabled: bool) {
        self.event_due = None;
        if enabled {
            self.next_regular = Instant::now();
        } else {
            self.off_check = Instant::now();
        }
    }

    fn checked_off(&mut self) {
        self.off_check = Instant::now() + TOGGLE_POLL;
    }

    fn note(&mut self, event: &Result<ProxyEvent, RecvError>) {
        if matches!(event, Err(RecvError::Closed)) {
            self.events = None;
        } else if wants(event) {
            self.event_due
                .get_or_insert(Instant::now() + EVENT_DEBOUNCE);
        }
    }

    fn due(&mut self, now: Instant) -> Option<Pass> {
        if now >= self.next_regular {
            self.next_regular = now + TICK;
            self.event_due = None;
            return Some(Pass::Regular);
        }
        if self.event_due.is_some_and(|due| now >= due) {
            self.event_due = None;
            return Some(Pass::Event);
        }
        None
    }
}

async fn cadences_for(ctx: &WatchContext, kind: Pass) -> Vec<Cadence> {
    match kind {
        Pass::Event => vec![Cadence::Event],
        Pass::Regular => {
            let mut due = vec![Cadence::Event, Cadence::Regular];
            match ctx.persist.web().last_wright_daily_pass().await {
                Ok(last) if daily_pass_due(last, Utc::now()) => due.push(Cadence::Daily),
                Ok(_) => {}
                Err(e) => tracing::warn!(error = %e, "wright: cannot read the last daily pass"),
            }
            due
        }
    }
}

fn log_ran(check: &str, outcome: &CheckOutcome, recorded: &RecordedRun) {
    tracing::info!(
        check,
        outcome = outcome.code(),
        opened = recorded.opened,
        recurred = recorded.recurred,
        healthy = recorded.healthy,
        "wright: check ran"
    );
}

fn log_record_failed(check: &str, e: &PersistError) {
    tracing::warn!(error = %e, check, "wright: recording a check run failed");
}

pub(crate) async fn pass(ctx: &WatchContext, kind: Pass, record: &WorkerRecord) {
    logs_collect::collect_on_regular(ctx, kind == Pass::Regular).await;
    if let Err(refusal) = ctx.persist.worker_role_admission(LEASE_ROLE, TICK).await {
        record.refused(refusal);
        return;
    }
    record.started();
    let ran = |empty| Ran::scheduled(empty, DueReason::Scheduled);
    let empty = match run_enabled_checks(ctx, kind).await {
        Ok(empty) => empty,
        Err(e) => {
            log_checks_load_failed(&e);
            return record.failed(&e.to_string(), ran(false)).await;
        }
    };
    crate::wright::triage::run(&ctx.persist).await;
    record.ran(ran(empty)).await;
}

async fn run_enabled_checks(ctx: &WatchContext, kind: Pass) -> Result<bool, PersistError> {
    let cadences: Vec<String> = cadences_for(ctx, kind)
        .await
        .into_iter()
        .map(|cadence| cadence.code().to_owned())
        .collect();
    let checks = ctx.persist.web().enabled_wright_checks(&cadences).await?;
    run_checks(ctx, &checks).await;
    Ok(checks.is_empty())
}

fn log_checks_load_failed(e: &PersistError) {
    tracing::warn!(error = %e, "wright: cannot load the enabled checks");
}

async fn run_checks(ctx: &WatchContext, checks: &[CheckRow]) {
    for check in checks {
        match run_check(check, ctx).await {
            Ok((outcome, recorded)) => log_ran(&check.name, &outcome, &recorded),
            Err(e) => log_record_failed(&check.name, &e),
        }
    }
}
