use crate::store::persistence::launch_repo::LaunchPersist as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use arc_swap::ArcSwap;
use chrono::Utc;
use tokio_util::sync::CancellationToken;

use super::health::{self, LastPass};
use super::rebuild::{PassReport, merge, rebuild};
use super::refresh::refresh;
use super::snapshot::KeeperCache;
use crate::circuit_breaker::CircuitBreaker;
use crate::feature_toggles::FeatureToggles;
use crate::feature_toggles::live_gate::wait_until_on;
use crate::state::AppState;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::work_threads::WorkThreadError;

pub const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::MEMORY_KEEPER_CARDS;
pub const TICK: Duration = Duration::from_secs(10);
const SWEEP_EVERY: Duration = Duration::from_secs(60);
const BUSY_BACKSTOP: chrono::Duration = chrono::Duration::seconds(600);
const BUSY_SOURCES_CURRENT: &str = "memory_keeper.busy_sources_current";
const BUSY_SOURCES: [RowChangedTable; 1] = [RowChangedTable::ThreadCardBusySources];
const BREAKER_THRESHOLD: u32 = 3;
const BREAKER_COOLDOWN_BASE: Duration = Duration::from_secs(30);
const BREAKER_COOLDOWN_MAX: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickOutcome {
    Built(PassReport),
    Failed,
    NotLeader,
    CircuitOpen,
}

pub struct Keeper {
    generation: Option<i64>,
    next_sweep: Instant,
    breaker: CircuitBreaker,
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
        }
    }

    pub async fn tick(&mut self, persist: &PersistHandle, now: Instant) -> TickOutcome {
        if !persist.holds_worker_role(LEASE_ROLE, TICK).await {
            self.generation = None;
            persist.forget_fresh(BUSY_SOURCES_CURRENT);
            health::record(LastPass::NotLeader { at: Utc::now() });
            return TickOutcome::NotLeader;
        }
        if self.breaker.should_skip(now) {
            return TickOutcome::CircuitOpen;
        }
        let sweep = self.next_sweep <= now;
        let result = self.pass(persist, sweep).await;
        self.breaker.record(result.is_ok(), now);
        match result {
            Ok(report) => {
                if sweep {
                    self.next_sweep = now + SWEEP_EVERY;
                }
                log_pass(&report, sweep);
                TickOutcome::Built(report)
            }
            Err(error) => {
                tracing::warn!(error = %error, "memory_keeper: card pass failed; cards keep their previous text");
                health::record(LastPass::Failed {
                    at: Utc::now(),
                    error: error.to_string(),
                });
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
    health::record(LastPass::Built {
        at: Utc::now(),
        rebuilt: report.rebuilt,
        written: report.written,
    });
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
    let toggles = state.feature_toggle_overlay.clone();
    let cache = state.keeper_snapshot.clone();
    state
        .tracker
        .spawn(run(persist, toggles, cache, state.shutdown()));
    log_spawned();
}

async fn run(
    persist: PersistHandle,
    toggles: Arc<ArcSwap<FeatureToggles>>,
    cache: KeeperCache,
    shutdown: CancellationToken,
) {
    let mut keeper = Keeper::new(Instant::now());
    while wait_until_on(&toggles, |t| t.memory_keeper, &shutdown).await {
        log_toggled_on();
        health::set_running(true);
        let alive = work_while_on(&persist, &toggles, &cache, &shutdown, &mut keeper).await;
        health::set_running(false);
        if !alive {
            return;
        }
        log_toggled_off();
    }
}

async fn work_while_on(
    persist: &PersistHandle,
    toggles: &ArcSwap<FeatureToggles>,
    cache: &KeeperCache,
    shutdown: &CancellationToken,
    keeper: &mut Keeper,
) -> bool {
    while toggles.load().memory_keeper {
        keeper.tick(persist, Instant::now()).await;
        refresh_snapshot(persist, cache).await;
        tokio::select! {
            biased;
            () = shutdown.cancelled() => return false,
            () = tokio::time::sleep(TICK) => {}
        }
    }
    true
}

async fn refresh_snapshot(persist: &PersistHandle, cache: &KeeperCache) {
    if let Err(error) = refresh(persist, cache).await {
        tracing::warn!(error = %error, "memory_keeper: card snapshot not refreshed; the previous one stays");
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
pub mod worker_tests;
