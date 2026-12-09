use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;

use crate::change_feed::{ChangeFeed, Generation};
use crate::session_state::EndReason;
use crate::store::models::RowChangedTable;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::workspace::ReapCandidate;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerSpec};
use crate::workspace::boot_id::CURRENT_BOOT_ID;

pub const WORKER: WorkerSpec =
    WorkerSpec::new("workspace_reaper", Cadence::Every(Duration::from_secs(120)));

pub fn spawn_workspace_reaper(
    persist: Option<PersistHandle>,
    feed: ChangeFeed,
    shutdown: CancellationToken,
    live_config: std::sync::Arc<crate::config::live::LiveConfig>,
    tracker: &tokio_util::task::TaskTracker,
) {
    let Some(persist) = persist else {
        log_not_spawning_no_persistence();
        return;
    };
    let Some(boot_id) = CURRENT_BOOT_ID.clone() else {
        log_not_spawning_no_boot_id();
        crate::worker_state::declined(Some(&persist), WORKER, Skip::NoBootId);
        return;
    };

    log_spawned(reap_interval(&live_config).as_secs(), &boot_id);

    let reaper = Reaper {
        persist,
        feed,
        boot_id,
    };
    tracker.spawn(run_reaper_loop(reaper, shutdown, live_config));
}

fn reap_interval(live_config: &crate::config::live::LiveConfig) -> Duration {
    Duration::from_secs(live_config.load().workspace_reap_interval_secs.max(1))
}

fn log_not_spawning_no_persistence() {
    tracing::debug!("workspace_reaper: no persistence — not spawning");
}

fn log_not_spawning_no_boot_id() {
    tracing::info!(
        "workspace_reaper: current boot id could not be determined on this platform — not spawning"
    );
}

fn log_spawned(interval_secs: u64, boot_id: &str) {
    tracing::info!(interval_secs, boot_id = %boot_id, "workspace_reaper: spawned");
}

struct Reaper {
    persist: PersistHandle,
    feed: ChangeFeed,
    boot_id: String,
}

async fn run_reaper_loop(
    reaper: Reaper,
    shutdown: CancellationToken,
    live_config: std::sync::Arc<crate::config::live::LiveConfig>,
) {
    let record = crate::worker_state::record(Some(&reaper.persist), WORKER).await;
    let mut held = HeldCandidates::default();
    let mut wait = Duration::ZERO;
    loop {
        tokio::select! {
            biased;

            _ = shutdown.cancelled() => {
                tracing::debug!("workspace_reaper: shutdown signalled, exiting");
                break;
            }
            _ = tokio::time::sleep(wait) => {
                recorded_tick(&reaper, &mut held, &record).await;
                wait = reap_interval(&live_config);
            }
        }
    }
}

async fn recorded_tick(
    reaper: &Reaper,
    held: &mut HeldCandidates,
    record: &crate::worker_state::WorkerRecord,
) {
    record.started();
    match tick(reaper, held).await {
        Ok(reaped) => {
            record
                .ran(Ran::scheduled(!reaped, DueReason::Scheduled))
                .await
        }
        Err(error) => {
            record
                .failed(error, Ran::scheduled(false, DueReason::Scheduled))
                .await;
        }
    }
}

async fn tick(reaper: &Reaper, held: &mut HeldCandidates) -> Result<bool, &'static str> {
    if held.needs_read(&reaper.feed, Instant::now()) {
        let since = reaper.feed.generation();
        match read_candidates(&reaper.persist, &reaper.boot_id).await {
            Some(candidates) => held.replace(candidates, since, Instant::now()),
            None => return Err("fetch_reap_candidates failed"),
        }
    }
    let dead = held.dead(is_process_alive);
    if dead.is_empty() {
        return Ok(false);
    }
    if reap_and_log(&reaper.persist, &dead).await {
        held.forget(&dead);
        return Ok(true);
    }
    Err("reap_dead_registrations failed")
}

pub const LAPSE_RECHECK: Duration = Duration::from_secs(3600);

const WATCHED: [RowChangedTable; 1] = [RowChangedTable::WorkspaceSessionRegistrations];

#[derive(Debug, Default)]
pub struct HeldCandidates {
    candidates: Vec<ReapCandidate>,
    since: Generation,
    read_at: Option<Instant>,
}

impl HeldCandidates {
    pub fn needs_read(&self, feed: &ChangeFeed, now: Instant) -> bool {
        let Some(read_at) = self.read_at else {
            return true;
        };
        !feed.is_fed()
            || feed.changed_since(&WATCHED, self.since)
            || now.saturating_duration_since(read_at) >= LAPSE_RECHECK
    }

    pub fn replace(&mut self, candidates: Vec<ReapCandidate>, since: Generation, now: Instant) {
        self.candidates = candidates;
        self.since = since;
        self.read_at = Some(now);
    }

    pub fn dead(&self, alive: impl Fn(i32) -> bool) -> Vec<(i64, EndReason)> {
        let mut dead: Vec<(i64, EndReason)> = self
            .candidates
            .iter()
            .filter_map(|c| {
                if c.pid.is_some_and(|pid| !alive(pid)) {
                    Some((c.session_id, EndReason::ReapedDeadPid))
                } else if c.lapsed {
                    Some((c.session_id, EndReason::LeaseLapsed))
                } else {
                    None
                }
            })
            .collect();
        dead.sort_unstable_by_key(|(id, _)| *id);
        dead.dedup_by_key(|(id, _)| *id);
        dead
    }

    pub fn forget(&mut self, reaped: &[(i64, EndReason)]) {
        self.candidates.retain(|c| {
            reaped
                .binary_search_by_key(&c.session_id, |(id, _)| *id)
                .is_err()
        });
    }
}

pub const LAPSED_LEASE_GRACE: chrono::Duration = chrono::Duration::hours(24);

pub async fn sweep_once(persist: &PersistHandle, boot_id: &str) {
    let dead = dead_candidate_ids(persist, boot_id).await;
    if dead.is_empty() {
        return;
    }
    let _ = reap_and_log(persist, &dead).await;
}

async fn dead_candidate_ids(persist: &PersistHandle, boot_id: &str) -> Vec<(i64, EndReason)> {
    let Some(candidates) = read_candidates(persist, boot_id).await else {
        return Vec::new();
    };
    let mut held = HeldCandidates::default();
    held.replace(candidates, 0, Instant::now());
    held.dead(is_process_alive)
}

async fn read_candidates(persist: &PersistHandle, boot_id: &str) -> Option<Vec<ReapCandidate>> {
    let lapsed_before = chrono::Utc::now() - LAPSED_LEASE_GRACE;
    match persist.fetch_reap_candidates(boot_id, lapsed_before).await {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!(error = %e, "workspace_reaper: fetch_reap_candidates failed");
            None
        }
    }
}

async fn reap_and_log(persist: &PersistHandle, dead: &[(i64, EndReason)]) -> bool {
    match persist.reap_dead_registrations(dead).await {
        Ok(outcome) => {
            if outcome.reaped > 0 {
                log_reaped(outcome.reaped);
            }
            true
        }
        Err(e) => {
            log_reap_failed(&e);
            false
        }
    }
}

fn log_reaped(reaped: i64) {
    tracing::info!(
        reaped,
        "workspace_reaper: reaped dead-process registrations"
    );
}

fn log_reap_failed(e: &crate::store::persistence::PersistError) {
    tracing::warn!(error = %e, "workspace_reaper: reap_dead_registrations failed");
}

#[cfg(unix)]
pub fn is_process_alive(pid: i32) -> bool {
    let Some(pid) = rustix::process::Pid::from_raw(pid) else {
        return false;
    };
    !matches!(
        rustix::process::test_kill_process(pid),
        Err(rustix::io::Errno::SRCH)
    )
}

#[cfg(not(unix))]
pub fn is_process_alive(_pid: i32) -> bool {
    true
}

#[cfg(test)]
#[path = "workspace_reaper_tests.rs"]
mod workspace_reaper_tests;
