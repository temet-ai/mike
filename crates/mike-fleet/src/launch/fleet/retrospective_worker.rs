use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::time::{Duration, Instant};

use chrono::Utc;

use super::definition::FleetDefinition;
use super::retrospective::{Job, Phase, save};
use crate::base_state::BaseState;
use crate::change_feed::{ChangeFeed, Generation};
use crate::circuit_breaker::CircuitBreaker;
use crate::launch::LaunchError;
use crate::store::models::proxy_event::RowChangedTable;
use crate::store::persistence::fleet::FleetRow;
use crate::store::persistence::launch::{LaunchListFilter, LaunchRow};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerSpec};

const POLL_SECONDS: i64 = 20;
const POLL: Duration = Duration::from_secs(20);
const LEASE_SECONDS: i64 = 180;
const MAX_ATTEMPTS: u32 = 3;

pub const WORKER: WorkerSpec = WorkerSpec::new(
    "fleet_retrospective",
    Cadence::Event {
        backstop: Some(super::idle::BACKSTOP),
    },
);

pub fn spawn(state: &BaseState) {
    let Some(persist) = state.persist().cloned() else {
        return;
    };
    let state = state.clone();
    state.tracker.clone().spawn(async move {
        let record = crate::worker_state::record(Some(&persist), WORKER).await;
        let mut breaker = CircuitBreaker::new(3, Duration::from_secs(60), Duration::from_secs(900));
        let mut queue = QueueGate::default();
        let mut audits = AuditGate::default();
        loop {
            let since = state.change_feed.generation();
            let busy = tick(&state, &persist, &mut breaker, &mut queue, &mut audits).await;
            if breaker.should_skip(Instant::now()) {
                record.skipped(Skip::BreakerOpen);
            } else {
                record
                    .ran(Ran::scheduled(!busy, DueReason::Scheduled))
                    .await;
            }
            if !super::idle::pause(&state, busy, POLL, since).await {
                break;
            }
        }
    });
}

/// Decides when the retrospective queue is worth reading. A job enters the
/// queue only when a `launch.fleets` row changes (a fleet reaches done with a
/// retrospective job), so while the last read found nothing, a wake caused by
/// a `launch.launches` write leaves the queue unread. A missed notice resyncs
/// the feed, which counts as a change.
#[derive(Debug, Default)]
pub struct QueueGate {
    /// Feed generation taken before the last read that found an empty queue.
    empty_at: Option<Generation>,
}

impl QueueGate {
    pub fn due(&self, feed: &ChangeFeed) -> bool {
        match self.empty_at {
            None => true,
            Some(at) => !feed.is_fed() || feed.changed_since(&[RowChangedTable::LaunchFleets], at),
        }
    }

    /// Records a read: `before` is the feed generation taken before it.
    pub fn read(&mut self, before: Generation, found: bool) {
        self.empty_at = (!found).then_some(before);
    }

    /// Forces the next tick to read the queue.
    pub fn retry(&mut self) {
        self.empty_at = None;
    }
}

/// How long after a `launch.fleets` change the open rule audits are read on
/// every tick, so an audit launch recorded just after the fleet closed is seen.
pub const AUDIT_SETTLE: Duration = Duration::from_secs(120);

/// Decides when the open rule audits are worth reading. A rule audit is
/// launched only right after a fleet closes, which writes its `launch.fleets`
/// row, so while the last read found none open, a wake caused by an unrelated
/// `launch.launches` write leaves them unread. After a fleet change the audits
/// are read on every tick for [`AUDIT_SETTLE`], which covers the audit launch
/// row landing after the fleet row. A missed notice resyncs the feed, which
/// counts as a change.
#[derive(Debug, Default)]
pub struct AuditGate {
    /// Feed generation taken before the last read that found no open audit.
    empty_at: Option<Generation>,
    /// Audits are read on every tick until this instant.
    watch_until: Option<Instant>,
}

impl AuditGate {
    pub fn due(&mut self, feed: &ChangeFeed, now: Instant) -> bool {
        let Some(at) = self.empty_at else {
            return true;
        };
        if !feed.is_fed() {
            return true;
        }
        if feed.changed_since(&[RowChangedTable::LaunchFleets], at) {
            self.watch_until = Some(now + AUDIT_SETTLE);
            return true;
        }
        self.watching(now)
    }

    /// Whether the settle window after a fleet change is still running.
    pub fn watching(&self, now: Instant) -> bool {
        self.watch_until.is_some_and(|until| now < until)
    }

    /// Records a read: `before` is the feed generation taken before it.
    pub fn read(&mut self, before: Generation, open: bool) {
        self.empty_at = (!open).then_some(before);
    }
}

/// One pass over open rule audits and pending retrospectives. Returns whether
/// any was found, so the loop keeps ticking only while there is work.
async fn tick(
    state: &BaseState,
    persist: &PersistHandle,
    breaker: &mut CircuitBreaker,
    queue: &mut QueueGate,
    audits: &mut AuditGate,
) -> bool {
    let audits_open = read_audits(state, persist, audits).await;
    if breaker.should_skip(Instant::now()) {
        queue.retry();
        return true;
    }
    if !queue.due(&state.change_feed) {
        return audits_open;
    }
    let before = state.change_feed.generation();
    let rows = match persist.fleet().pending_fleet_retrospectives().await {
        Ok(rows) => rows,
        Err(err) => {
            tracing::warn!(error = %err, "fleet retrospective queue could not be read");
            queue.retry();
            return true;
        }
    };
    queue.read(before, !rows.is_empty());
    let busy = audits_open || !rows.is_empty();
    for row in rows {
        if breaker.should_skip(Instant::now()) {
            break;
        }
        process_owned(state, persist, &row, breaker).await;
    }
    busy
}

/// Closes finished rule audits when they are due to be read. Returns whether
/// the loop should keep ticking for them.
async fn read_audits(state: &BaseState, persist: &PersistHandle, gate: &mut AuditGate) -> bool {
    let now = Instant::now();
    if !gate.due(&state.change_feed, now) {
        return false;
    }
    let before = state.change_feed.generation();
    let open = super::rule_audit::close_finished(state, persist).await;
    gate.read(before, open);
    open || gate.watching(now)
}

async fn process_owned(
    state: &BaseState,
    persist: &PersistHandle,
    row: &FleetRow,
    breaker: &mut CircuitBreaker,
) {
    let owner = row
        .definition
        .pointer("/retrospective_job/host")
        .and_then(serde_json::Value::as_str);
    let host = super::retrospective::local_host();
    if owner.is_some_and(|owner| !owner.is_empty() && owner != host) {
        return;
    }
    if host.is_empty() && !checkout_here(persist, row).await {
        return;
    }
    if let Err(err) = process(state, persist, row, breaker).await {
        tracing::warn!(fleet = %row.slug, error = %err, "fleet retrospective remains pending");
    }
}

async fn checkout_here(persist: &PersistHandle, row: &FleetRow) -> bool {
    match persist.fleet().fleet_folder(row).await {
        Ok(folder) => super::here::checkout_present(&folder),
        Err(error) => {
            tracing::debug!(fleet = %row.slug, %error, "fleet retrospective waits for the machine that holds its checkout");
            false
        }
    }
}

pub fn observe(job: &mut Job, launch: Option<&LaunchRow>, alive: impl Fn(i32) -> bool) {
    let Some(launch) = launch else { return };
    let live = launch.pid.is_some_and(&alive);
    if live || (launch.opened && launch.closed_at.is_none() && launch.pid.is_none()) {
        job.phase = Phase::Running;
        job.problem = None;
    } else if launch.opened {
        job.phase = Phase::Cleanup;
    } else {
        job.phase = Phase::Blocked;
        job.problem = Some("launch outcome is uncertain; inspect the recorded session before retrying or removing its checkout".to_string());
    }
}

pub fn failed(job: &mut Job, problem: String, transient: bool) {
    job.problem = Some(problem);
    job.phase = match (transient, job.attempts < MAX_ATTEMPTS) {
        (true, true) => Phase::Pending,
        (true, false) => Phase::Blocked,
        (false, _) => Phase::Cleanup,
    };
    job.next_at = Utc::now() + chrono::Duration::seconds(60 * 2_i64.pow(job.attempts.min(6)));
}

async fn process(
    state: &BaseState,
    persist: &PersistHandle,
    row: &FleetRow,
    breaker: &mut CircuitBreaker,
) -> Result<(), PersistError> {
    let def = FleetDefinition::from_value(&row.definition).map_err(PersistError::DataInvariant)?;
    let Some(mut job) = def.retrospective_job else {
        return Ok(());
    };
    if job.next_at > Utc::now() {
        return Ok(());
    }
    if job.phase == Phase::Cleanup {
        return cleanup(persist, row, job).await;
    }
    let launch = persist.launch().find_launch_by_session(job.session).await?;
    if launch.is_some() {
        observe(
            &mut job,
            launch.as_ref(),
            crate::workspace_reaper::is_process_alive,
        );
        job.next_at = Utc::now() + chrono::Duration::seconds(POLL_SECONDS);
        save(persist, row, &job).await?;
        return Ok(());
    }
    begin(state, persist, row, job, breaker).await
}

async fn begin(
    state: &BaseState,
    persist: &PersistHandle,
    row: &FleetRow,
    mut job: Job,
    breaker: &mut CircuitBreaker,
) -> Result<(), PersistError> {
    if job.attempts >= MAX_ATTEMPTS {
        failed(
            &mut job,
            "retrospective retry budget exhausted".to_string(),
            true,
        );
        save(persist, row, &job).await?;
        return Ok(());
    }
    let def =
        FleetDefinition::from_value(&job.source_definition).map_err(PersistError::DataInvariant)?;
    if def.retrospective.write.is_some()
        && let Some(problem) = write_blocker(persist, row, &job, &def).await?
    {
        job.problem = Some(problem);
        job.next_at = Utc::now() + chrono::Duration::minutes(5);
        save(persist, row, &job).await?;
        return Ok(());
    }
    job.phase = Phase::Launching;
    job.attempts += 1;
    job.next_at = Utc::now() + chrono::Duration::seconds(LEASE_SECONDS);
    let Some(claimed) = save(persist, row, &job).await? else {
        return Ok(());
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(120),
        super::retrospective_launch::launch(state, persist, row, &job),
    )
    .await;
    match outcome {
        Ok(Ok(())) => {
            breaker.record(true, Instant::now());
            job.problem = None;
            save(persist, &claimed, &job).await?;
        }
        Ok(Err(err)) => {
            breaker.record(false, Instant::now());
            failed(&mut job, err.to_string(), transient(&err));
            save(persist, &claimed, &job).await?;
        }
        Err(_) => {
            breaker.record(false, Instant::now());
            job.problem =
                Some("launch timed out; checking the durable launch before any retry".to_string());
            save(persist, &claimed, &job).await?;
        }
    }
    Ok(())
}

fn transient(err: &LaunchError) -> bool {
    matches!(
        err,
        LaunchError::Io { .. }
            | LaunchError::Timeout { .. }
            | LaunchError::BackendResponse { .. }
            | LaunchError::BackendUnavailable { .. }
            | LaunchError::Failed(_)
    )
}

pub(super) const CLOSE_REASON: &str = "retrospective finished: its process has exited";

pub(super) async fn cleanup(
    persist: &PersistHandle,
    row: &FleetRow,
    mut job: Job,
) -> Result<(), PersistError> {
    let def =
        FleetDefinition::from_value(&job.source_definition).map_err(PersistError::DataInvariant)?;
    let launch = persist.launch().find_launch_by_session(job.session).await?;
    if let Some(launch) = &launch
        && !safe_to_cleanup(launch, crate::workspace_reaper::is_process_alive)
    {
        job.phase = Phase::Blocked;
        job.problem =
            Some("retrospective process may still be alive; checkout retained".to_string());
        save(persist, row, &job).await?;
        return Ok(());
    }
    if job.problem.is_none() {
        job.problem = super::retrospective_outcome::verdict(persist, row, &def, &job).await?;
    }
    persist.launch().close_run(&job.run_id).await?;
    if let Some(launch) = launch.filter(|launch| launch.closed_at.is_none()) {
        persist
            .launch()
            .record_launch_closed(launch.id, CLOSE_REASON, Some(true))
            .await?;
    }
    super::cleanup::after_close(persist, row, &def, &job.source_run).await;
    job.phase = if job.problem.is_some() {
        Phase::Failed
    } else {
        Phase::Finished
    };
    save(persist, row, &job).await?;
    if let Some(problem) = &job.problem {
        super::retrospective_outcome::tell(persist, row, &def, problem).await;
    }
    Ok(())
}

pub fn safe_to_cleanup(launch: &LaunchRow, alive: impl Fn(i32) -> bool) -> bool {
    match launch.pid {
        Some(pid) => !alive(pid),
        None => launch.closed_at.is_some() && launch.close_process_exited == Some(true),
    }
}

async fn write_blocker(
    persist: &PersistHandle,
    row: &FleetRow,
    job: &Job,
    def: &FleetDefinition,
) -> Result<Option<String>, PersistError> {
    let fleets = persist.fleet().fleet_checkout_users().await?;
    if let Some(other) = super::cleanup::other_user_of(&def.repo, row.fleet_uuid, &fleets) {
        return Ok(Some(format!(
            "write-capable retrospective waits for fleet {other} to release its checkout"
        )));
    }
    let launches = persist
        .launch()
        .list_launches(&LaunchListFilter {
            run_id: Some(job.source_run.clone()),
            run_id_prefix: None,
            open_only: false,
            backend: None,
            limit: i64::MAX,
        })
        .await?;
    let still_live = launches.iter().any(|launch| {
        launch
            .pid
            .is_some_and(crate::workspace_reaper::is_process_alive)
            || (launch.opened && launch.pid.is_none() && launch.closed_at.is_none())
    });
    Ok(still_live.then(|| {
        "write-capable retrospective waits for the source run's processes to exit".to_string()
    }))
}

#[cfg(test)]
#[path = "retrospective_worker_tests.rs"]
mod retrospective_worker_tests;
