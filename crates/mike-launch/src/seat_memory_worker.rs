use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::base_state::BaseState;
use crate::feature_toggles::live_gate::wait_until_on_recorded;
use crate::mike_state::InForce;
use crate::session_state::actors::{Policy, SEATS};
use crate::store::persistence::seat_memory::{SeatMemoryMarks, SeatMemoryRefresh};
use crate::store::persistence::{PersistError, PersistHandle};
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod skip_tests;

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::SEAT_MEMORY_INDEX;
const TICK: Duration = Duration::from_secs(30);
const BACKSTOP: Duration = Duration::from_secs(30 * 60);
const MIN_INTERVAL: Duration = Duration::from_secs(5 * 60);

pub const POLICY: Policy = Policy::new("seat_memory", SEATS)
    .skipping_ended()
    .uncounted();

pub const WORKER: WorkerSpec =
    WorkerSpec::new("seat_memory_index", Cadence::Every(TICK)).role(LEASE_ROLE);

pub fn spawn_seat_memory_worker(state: &BaseState) {
    let Some(persist) = state.persist().cloned() else {
        log_not_spawned("no persistence");
        return;
    };
    let toggles = state.in_force.clone();
    state.tracker.spawn(run(persist, toggles, state.shutdown()));
    log_spawned();
}

#[derive(Debug, Default)]
pub struct RefreshMark {
    generation: Option<i64>,
    marks: Option<SeatMemoryMarks>,
    swept_at: Option<Instant>,
    refreshed_at: Option<Instant>,
}

impl RefreshMark {
    pub fn due(&self, generation: i64, now: Instant) -> bool {
        (self.generation != Some(generation) && self.interval_passed(now)) || self.sweep_due(now)
    }

    fn interval_passed(&self, now: Instant) -> bool {
        self.refreshed_at
            .is_none_or(|at| now.duration_since(at) >= MIN_INTERVAL)
    }

    pub fn since(&self, now: Instant) -> Option<SeatMemoryMarks> {
        if self.full_sweep_due(now) {
            None
        } else {
            self.marks
        }
    }

    pub fn record(&mut self, generation: i64, now: Instant, refresh: Refreshed) {
        self.generation = Some(generation);
        self.marks = Some(refresh.marks);
        self.refreshed_at = Some(now);
        if refresh.swept {
            self.swept_at = Some(now);
        }
    }

    fn sweep_due(&self, now: Instant) -> bool {
        self.marks.is_none()
            || self
                .refreshed_at
                .is_none_or(|at| now.duration_since(at) >= BACKSTOP)
    }

    fn full_sweep_due(&self, now: Instant) -> bool {
        self.marks.is_none()
            || self
                .swept_at
                .is_none_or(|at| now.duration_since(at) >= SWEEP)
    }
}

const SWEEP: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Debug, Clone, Copy)]
pub struct Refreshed {
    pub marks: SeatMemoryMarks,
    pub swept: bool,
}

async fn run(persist: PersistHandle, toggles: InForce, shutdown: CancellationToken) {
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    let mut mark = RefreshMark::default();
    while wait_until_on_recorded(&toggles, |t| t.seat_memory_index, &shutdown, &record).await {
        if !work_while_on(&persist, &toggles, &shutdown, &mut mark, &record).await {
            return;
        }
        mark = RefreshMark::default();
        log_disabled();
    }
}

async fn work_while_on(
    persist: &PersistHandle,
    toggles: &InForce,
    shutdown: &CancellationToken,
    mark: &mut RefreshMark,
    record: &WorkerRecord,
) -> bool {
    while toggles.toggles().seat_memory_index {
        step(persist, mark, record).await;
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            () = tokio::time::sleep(TICK) => {}
        }
    }
    true
}

async fn step(persist: &PersistHandle, mark: &mut RefreshMark, record: &WorkerRecord) {
    if !persist.holds_worker_role(LEASE_ROLE, TICK).await {
        *mark = RefreshMark::default();
        record.skipped(Skip::LeaseHeldElsewhere);
        return;
    }
    record.started();
    match pass(persist, mark).await {
        Ok(empty) => {
            record
                .ran(Ran::scheduled(empty, DueReason::Scheduled))
                .await
        }
        Err(error) => {
            record
                .failed(&error, Ran::scheduled(false, DueReason::Scheduled))
                .await;
        }
    }
}

async fn pass(persist: &PersistHandle, mark: &mut RefreshMark) -> Result<bool, String> {
    let generation = match persist.launch().seat_memory_generation().await {
        Ok(generation) => generation,
        Err(e) => {
            log_failed("generation read", &e);
            return Err(e.to_string());
        }
    };
    let now = Instant::now();
    if mark.due(generation, now) {
        return refresh(persist, mark, generation, now).await;
    }
    Ok(true)
}

async fn refresh(
    persist: &PersistHandle,
    mark: &mut RefreshMark,
    generation: i64,
    now: Instant,
) -> Result<bool, String> {
    let since = mark.since(now);
    match persist.launch().refresh_seat_memory_items(since).await {
        Ok(outcome) => {
            let refreshed = Refreshed {
                marks: outcome.marks,
                swept: since.is_none(),
            };
            mark.record(generation, now, refreshed);
            let empty = outcome.written == 0 && outcome.removed == 0;
            log_refreshed(outcome);
            Ok(empty)
        }
        Err(e) => {
            log_failed("refresh", &e);
            Err(e.to_string())
        }
    }
}

fn log_not_spawned(reason: &str) {
    tracing::debug!(reason, "seat_memory_index: not spawning");
}

fn log_spawned() {
    tracing::info!(
        tick_secs = TICK.as_secs(),
        "seat_memory_index: worker spawned"
    );
}

fn log_disabled() {
    tracing::info!("seat_memory_index: disabled via feature toggle — paused until it is turned on");
}

fn log_failed(what: &str, e: &PersistError) {
    tracing::warn!(error = %e, what, "seat_memory_index: step failed");
}

fn log_refreshed(outcome: SeatMemoryRefresh) {
    tracing::info!(
        items = outcome.items,
        written = outcome.written,
        removed = outcome.removed,
        "seat_memory_index: refreshed"
    );
}
