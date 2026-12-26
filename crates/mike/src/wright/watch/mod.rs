use crate::store::persistence::web_repo::WebPersist as _;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::mike_state::{InForce, MikeState};
use crate::state::AppState;
use crate::store::persistence::PersistError;
use crate::store::persistence::wright::{CheckRow, RecordedRun};
use crate::worker_state::{DueReason, Ran, Skip, WorkerRecord, WorkerSpec};
use crate::wright::definition::parse_subject;
use crate::wright::{Cadence, CheckOutcome, RunScope};

pub(crate) mod bounded;
pub(crate) mod catalogue;
pub(crate) mod counters;
pub(crate) mod forks;
pub(crate) mod logs;
pub(crate) mod logs_collect;
pub(crate) mod logs_evidence;
pub(crate) mod logs_identity;
pub(crate) mod logs_pairs;
pub(crate) mod logs_template;
pub(crate) mod logs_text;
pub(crate) mod notices;
pub(crate) mod wakes;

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
mod injection_repeats_tests;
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
mod wakes_tests;
#[cfg(test)]
mod wright_state_checks_tests;

#[cfg(test)]
pub(crate) use catalogue::run_check;
pub(crate) use catalogue::{WatchContext, run_check_for};
use notices::{Noticed, Notices};
use wakes::{Wakes, Woken};

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::WRIGHT_WATCH;
const TICK: Duration = Duration::from_secs(5 * 60);
pub(crate) const TOGGLE_POLL: Duration = Duration::from_secs(15);
pub const WORKER: WorkerSpec =
    WorkerSpec::new("wright_watch", crate::worker_state::Cadence::Every(TICK)).role(LEASE_ROLE);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Pass {
    Woken(Woken),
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
    let notices = Notices::new(
        crate::mike_state::cache().subscribe(),
        state.change_feed.clone(),
    );
    state
        .tracker
        .spawn(run(ctx, toggles, notices, state.shutdown()));
    log_spawned();
}

async fn run(
    mut ctx: WatchContext,
    toggles: InForce,
    mut notices: Notices,
    shutdown: CancellationToken,
) {
    ctx.machine = ctx.persist.host_machine();
    ctx.repo_root = logs_collect::discover_root().await;
    let record = crate::worker_state::record(Some(&ctx.persist), WORKER).await;
    watch(&mut notices, &toggles, &record, &shutdown, |kind| {
        pass(&ctx, kind, &record)
    })
    .await;
}

async fn watch<F, Fut>(
    notices: &mut Notices,
    toggles: &InForce,
    record: &WorkerRecord,
    shutdown: &CancellationToken,
    mut pass: F,
) where
    F: FnMut(Pass) -> Fut,
    Fut: Future<Output = bool>,
{
    let mut schedule = Schedule::new(toggles.toggles().wright, &notices.state());
    while step(&mut schedule, notices, toggles, record, shutdown, &mut pass).await {}
}

pub(crate) async fn step<F, Fut>(
    schedule: &mut Schedule,
    notices: &mut Notices,
    toggles: &InForce,
    record: &WorkerRecord,
    shutdown: &CancellationToken,
    pass: &mut F,
) -> bool
where
    F: FnMut(Pass) -> Fut,
    Fut: Future<Output = bool>,
{
    schedule.switch(toggles.toggles().wright, &notices.state());
    tokio::select! {
        biased;
        () = shutdown.cancelled() => return false,
        () = tokio::time::sleep_until(schedule.wake()) => {}
        noticed = notices.next() => {
            schedule.note(noticed, &notices.state());
            return true;
        }
    }
    if !schedule.enabled {
        schedule.checked_off();
        record.skipped(Skip::ToggleOff);
        return true;
    }
    schedule.note(Noticed::State, &notices.state());
    if let Some(kind) = schedule.due(Instant::now()) {
        schedule.holds_role = pass(kind).await;
    }
    true
}

pub(crate) struct Schedule {
    enabled: bool,
    holds_role: bool,
    wakes: Wakes,
    next_regular: Instant,
    off_check: Instant,
}

impl Schedule {
    pub(crate) fn new(enabled: bool, state: &MikeState) -> Self {
        let now = Instant::now();
        let mut wakes = Wakes::default();
        wakes.pass_over(state);
        Self {
            enabled,
            holds_role: false,
            wakes,
            next_regular: now,
            off_check: now,
        }
    }

    fn wake(&self) -> Instant {
        if !self.enabled {
            return self.off_check;
        }
        self.wakes
            .next_due()
            .map_or(self.next_regular, |due| due.min(self.next_regular))
            .min(Instant::now() + TOGGLE_POLL)
    }

    fn switch(&mut self, enabled: bool, state: &MikeState) {
        if enabled == self.enabled {
            return;
        }
        self.wakes.pass_over(state);
        log_toggled(enabled);
        self.enabled = enabled;
        if enabled {
            self.next_regular = Instant::now();
        } else {
            self.off_check = Instant::now();
        }
    }

    fn checked_off(&mut self) {
        self.off_check = Instant::now() + TOGGLE_POLL;
    }

    fn note(&mut self, noticed: Noticed, state: &MikeState) {
        if !self.enabled || !self.holds_role {
            return self.wakes.pass_over(state);
        }
        match noticed {
            Noticed::State => self.wakes.note_state(state, Instant::now()),
            Noticed::RequestError => self.wakes.note_error(Instant::now()),
        }
    }

    fn due(&mut self, now: Instant) -> Option<Pass> {
        if now >= self.next_regular {
            self.next_regular = now + TICK;
            return Some(Pass::Regular);
        }
        self.wakes.take_due(now).map(Pass::Woken)
    }
}

async fn cadences(ctx: &WatchContext) -> Vec<String> {
    let mut due = vec![Cadence::Event, Cadence::Regular];
    match ctx.persist.web().last_wright_daily_pass().await {
        Ok(last) if daily_pass_due(last, Utc::now()) => due.push(Cadence::Daily),
        Ok(_) => {}
        Err(e) => tracing::warn!(error = %e, "wright: cannot read the last daily pass"),
    }
    due.into_iter()
        .map(|cadence| cadence.code().to_owned())
        .collect()
}

fn log_ran(check: &str, scope: &RunScope, outcome: &CheckOutcome, recorded: &RecordedRun) {
    tracing::info!(
        check,
        subject = scope.subject.as_deref(),
        woken_by = ?scope.woken_by,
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

pub(crate) async fn pass(ctx: &WatchContext, kind: Pass, record: &WorkerRecord) -> bool {
    logs_collect::collect_on_regular(ctx, kind == Pass::Regular).await;
    if let Err(refusal) = ctx.persist.worker_role_admission(LEASE_ROLE, TICK).await {
        record.refused(refusal);
        return false;
    }
    record.started();
    let ran = |empty| Ran::scheduled(empty, DueReason::Scheduled);
    match run_due(ctx, kind).await {
        Ok(empty) => {
            crate::wright::triage::run(&ctx.persist).await;
            record.ran(ran(empty)).await;
        }
        Err(e) => {
            log_checks_load_failed(&e);
            record.failed(&e.to_string(), ran(false)).await;
        }
    }
    true
}

async fn run_due(ctx: &WatchContext, kind: Pass) -> Result<bool, PersistError> {
    match kind {
        Pass::Regular => run_scheduled(ctx).await,
        Pass::Woken(woken) => run_woken(ctx, &woken).await,
    }
}

pub(crate) async fn run_scheduled(ctx: &WatchContext) -> Result<bool, PersistError> {
    let cadences = cadences(ctx).await;
    let fed = ctx.persist.feed_memos.fed_feed().is_some();
    let checks = ctx
        .persist
        .web()
        .enabled_wright_checks(&cadences, fed)
        .await?;
    for check in &checks {
        run_scope(ctx, check, RunScope::default()).await;
    }
    Ok(checks.is_empty())
}

pub(crate) async fn run_woken(ctx: &WatchContext, woken: &Woken) -> Result<bool, PersistError> {
    let mut empty = true;
    for check in &ctx.persist.web().woken_wright_checks().await? {
        match wakes::scopes(check, woken) {
            Ok(scopes) => {
                for scope in scopes {
                    empty = false;
                    run_scope(ctx, check, scope).await;
                }
            }
            Err(reason) => log_cannot_wake(&check.name, &reason),
        }
    }
    Ok(empty)
}

fn log_cannot_wake(check: &str, reason: &str) {
    tracing::warn!(check, reason, "wright: this check cannot be woken");
}

fn log_checks_load_failed(e: &PersistError) {
    tracing::warn!(error = %e, "wright: cannot load the enabled checks");
}

async fn run_scope(ctx: &WatchContext, check: &CheckRow, scope: RunScope) {
    let failed = run_one(ctx, check, &scope).await;
    if !failed || scope.subject.is_some() {
        return;
    }
    for subject in subjects_of(ctx, check).await {
        let alone = RunScope {
            subject: Some(subject),
            ..scope.clone()
        };
        run_one(ctx, check, &alone).await;
    }
}

async fn subjects_of(ctx: &WatchContext, check: &CheckRow) -> Vec<String> {
    let Ok(Some(kind)) = parse_subject(&check.params) else {
        return Vec::new();
    };
    let mut subjects = wakes::subjects_now(kind, &crate::mike_state::cache().current());
    match ctx.persist.web().open_wright_subjects(&check.name).await {
        Ok(open) => subjects.extend(open),
        Err(e) => log_record_failed(&check.name, &e),
    }
    subjects.into_iter().collect()
}

async fn run_one(ctx: &WatchContext, check: &CheckRow, scope: &RunScope) -> bool {
    match run_check_for(check, ctx, scope).await {
        Ok((outcome, recorded)) => {
            log_ran(&check.name, scope, &outcome, &recorded);
            matches!(outcome, CheckOutcome::Unknown(_))
        }
        Err(e) => {
            log_record_failed(&check.name, &e);
            false
        }
    }
}
