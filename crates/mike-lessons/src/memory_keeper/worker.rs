use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::rebuild::{PassReport, merge, rebuild};
use super::refresh::refresh;
use super::snapshot::{KeeperCache, KeeperSeen};
use crate::circuit_breaker::CircuitBreaker;
use crate::feature_toggles::live_gate::wait_until_on_recorded;
use crate::mike_state::InForce;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::work_threads::WorkThreadError;
use crate::worker_state::{Cadence, DueReason, Ran, Refusal, Skip, WorkerRecord, WorkerSpec};

pub const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::MEMORY_KEEPER_CARDS;
pub const TICK: Duration = Duration::from_secs(10);
pub const WORKER: WorkerSpec =
    WorkerSpec::new("memory_keeper", Cadence::Every(TICK)).role(LEASE_ROLE);
const SWEEP_EVERY: Duration = Duration::from_secs(60);
const BUSY_BACKSTOP: chrono::Duration = chrono::Duration::seconds(600);
const BUSY_SOURCES_CURRENT: &str = "memory_keeper.busy_sources_current";
const BUSY_SOURCES: [RowChangedTable; 1] = [RowChangedTable::ThreadCardBusySources];
const BREAKER_THRESHOLD: u32 = 3;
const BREAKER_COOLDOWN_BASE: Duration = Duration::from_secs(30);
const BREAKER_COOLDOWN_MAX: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickOutcome {
    Built(PassReport),
    Failed,
    NotAdmitted(Refusal),
    CircuitOpen,
}

pub struct Keeper {
    generation: Option<i64>,
    next_sweep: Instant,
    breaker: CircuitBreaker,
    record: WorkerRecord,
}

impl Keeper {
    pub fn new(now: Instant) -> Self {
        Self {
            generation: None,
            next_sweep: now,
            breaker: CircuitBreaker::new(
                BREAKER_THRESHOLD,
                BREAKER_COOLDOWN_BASE,
                BREAKER_COOLDOWN_MAX,
            ),
            record: WorkerRecord::detached(WORKER),
        }
    }

    pub fn with_record(mut self, record: WorkerRecord) -> Self {
        self.record = record;
        self
    }

    pub async fn tick(&mut self, persist: &PersistHandle, now: Instant) -> TickOutcome {
        if let Err(refusal) = persist.worker_role_admission(LEASE_ROLE, TICK).await {
            self.generation = None;
            persist.forget_fresh(BUSY_SOURCES_CURRENT);
            self.record.refused(refusal.clone());
            return TickOutcome::NotAdmitted(refusal);
        }
        if self.breaker.should_skip(now) {
            self.record.skipped(Skip::BreakerOpen);
            return TickOutcome::CircuitOpen;
        }
        let sweep = self.next_sweep <= now;
        self.record.started();
        let result = self.pass(persist, sweep).await;
        self.breaker.record(result.is_ok(), now);
        match result {
            Ok(report) => {
                if sweep {
                    self.next_sweep = now + SWEEP_EVERY;
                }
                log_pass(&report, sweep);
                let ran = Ran::scheduled(report.rebuilt == 0, DueReason::Scheduled);
                self.record.ran(ran).await;
                TickOutcome::Built(report)
            }
            Err(error) => {
                tracing::warn!(error = %error, "memory_keeper: card pass failed; cards keep their previous text");
                let ran = Ran::scheduled(false, DueReason::Scheduled);
                self.record.failed(&error.to_string(), ran).await;
                TickOutcome::Failed
            }
        }
    }

    async fn pass(
        &mut self,
        persist: &PersistHandle,
        sweep: bool,
    ) -> Result<PassReport, WorkThreadError> {
        let generation = persist.launch().thread_card_sources_generation().await?;
        let mut dirty = Vec::new();
        if self.generation != Some(generation) {
            dirty.extend(persist.launch().thread_cards_behind_their_threads().await?);
        }
        let busy = sweep && !persist.is_fresh(BUSY_SOURCES_CURRENT, &BUSY_SOURCES, Utc::now());
        let ticket = persist.fresh_ticket();
        if busy {
            dirty.extend(
                persist
                    .launch()
                    .thread_cards_behind_their_busy_sources()
                    .await?,
            );
        }
        let report = rebuild(persist, &merge(dirty)).await?;
        self.generation = Some(generation);
        if busy {
            persist.mark_fresh(
                BUSY_SOURCES_CURRENT,
                ticket,
                Some(Utc::now() + BUSY_BACKSTOP),
            );
        }
        Ok(report)
    }
}

fn log_pass(report: &PassReport, sweep: bool) {
    if report.rebuilt > 0 {
        tracing::debug!(
            rebuilt = report.rebuilt,
            written = report.written,
            sweep,
            "memory_keeper: cards rebuilt"
        );
    }
}

fn log_not_spawned(reason: &'static str) {
    tracing::debug!(reason, "memory_keeper: card worker not spawned");
}

fn log_spawned() {
    tracing::info!(
        tick_secs = TICK.as_secs(),
        "memory_keeper: card worker spawned"
    );
}

fn log_toggled_off() {
    tracing::info!("memory_keeper: toggle turned off, card worker paused until it is turned on");
}

fn log_toggled_on() {
    tracing::info!("memory_keeper: toggle on, card worker running");
}

fn spawnable(state: &AppState) -> Option<PersistHandle> {
    let persist = state.persist().cloned();
    if persist.is_none() {
        log_not_spawned("no persistence");
    }
    persist
}

pub fn spawn_memory_keeper(state: &AppState) {
    let Some(persist) = spawnable(state) else {
        return;
    };
    let toggles = state.in_force.clone();
    let cache = state.keeper_snapshot.clone();
    let seen = state.keeper_seen.clone();
    state
        .tracker
        .spawn(run(persist, toggles, cache, seen, state.shutdown()));
    log_spawned();
}

async fn run(
    persist: PersistHandle,
    toggles: InForce,
    cache: KeeperCache,
    seen: KeeperSeen,
    shutdown: CancellationToken,
) {
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    let mut keeper = Keeper::new(Instant::now()).with_record(record.clone());
    while wait_until_on_recorded(&toggles, |t| t.memory_keeper, &shutdown, &record).await {
        log_toggled_on();
        let alive = work_while_on(&persist, &toggles, &cache, &seen, &shutdown, &mut keeper).await;
        if !alive {
            return;
        }
        log_toggled_off();
    }
}

async fn work_while_on(
    persist: &PersistHandle,
    toggles: &InForce,
    cache: &KeeperCache,
    seen: &KeeperSeen,
    shutdown: &CancellationToken,
    keeper: &mut Keeper,
) -> bool {
    while toggles.toggles().memory_keeper {
        keeper.tick(persist, Instant::now()).await;
        refresh_snapshot(persist, cache, seen).await;
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            () = tokio::time::sleep(TICK) => {}
        }
    }
    true
}

async fn refresh_snapshot(persist: &PersistHandle, cache: &KeeperCache, seen: &KeeperSeen) {
    match refresh(persist, cache).await {
        Ok(true) => seen.keep_threads(&cache.load().thread_ids()),
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(error = %error, "memory_keeper: card snapshot not refreshed; the previous one stays");
        }
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
pub mod worker_tests;
