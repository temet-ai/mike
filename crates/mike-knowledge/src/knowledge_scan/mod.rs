pub mod declared;
pub mod files;
pub mod frontmatter;
pub mod machine;
pub mod sync;

#[cfg(test)]
pub mod declared_tests;
#[cfg(test)]
pub mod files_tests;
#[cfg(test)]
pub mod frontmatter_tests;
#[cfg(test)]
pub mod machine_db_tests;
#[cfg(test)]
pub mod machine_tests;
#[cfg(test)]
pub mod scan_test_support;
#[cfg(test)]
mod sync_conflict_db_tests;
#[cfg(test)]
pub mod sync_db_tests;
#[cfg(test)]
mod sync_restart_db_tests;

use std::path::PathBuf;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::semantic::KnowledgeState;
use crate::store::persistence::PersistHandle;
use crate::worker_state::{Cadence, DueReason, Ran, Skip, WorkerRecord, WorkerSpec};

pub use sync::{ScanMemo, ScanReport, scan_machine};

const TICK: Duration = Duration::from_secs(120);

pub const WORKER: WorkerSpec = WorkerSpec::new("knowledge_scan", Cadence::Every(TICK));

pub fn claude_home() -> Option<PathBuf> {
    if let Some(configured) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(configured));
    }
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".claude"))
}

pub fn spawn_knowledge_scan(state: &KnowledgeState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("knowledge_scan: no persistence, not spawning");
        return;
    };
    let Some(claude_home) = claude_home() else {
        tracing::warn!("knowledge_scan: neither CLAUDE_CONFIG_DIR nor HOME is set, not spawning");
        crate::worker_state::declined(Some(&persist), WORKER, Skip::NoClaudeHome);
        return;
    };
    let shutdown = state.shutdown();
    state.tracker.spawn(async move {
        run(persist, claude_home, shutdown).await;
    });
}

async fn run(persist: PersistHandle, claude_home: PathBuf, shutdown: CancellationToken) {
    let record = crate::worker_state::record(Some(&persist), WORKER).await;
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut memo = ScanMemo::default();
    let mut legacy_merged = false;
    loop {
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return,
            _ = interval.tick() => {
                tick(&persist, &claude_home, &mut memo, &mut legacy_merged, &record).await;
            }
        }
    }
}

async fn tick(
    persist: &PersistHandle,
    claude_home: &std::path::Path,
    memo: &mut ScanMemo,
    legacy_merged: &mut bool,
    record: &WorkerRecord,
) {
    let Some(machine) = joined_machine(persist) else {
        record.skipped(Skip::NoHostMachine);
        return;
    };
    record.started();
    if !*legacy_merged {
        *legacy_merged = merge_legacy(persist, machine).await;
    }
    let scanned = scan_machine(persist, machine, claude_home, memo).await;
    record_origins(persist, machine).await;
    record_scan(record, scanned).await;
}

async fn record_scan<E: std::fmt::Display>(record: &WorkerRecord, scanned: Result<ScanReport, E>) {
    let due = Ran::scheduled(false, DueReason::Scheduled);
    match scanned {
        Ok(report) => {
            log_report(&report);
            record
                .ran(Ran {
                    empty: !report.changed(),
                    ..due
                })
                .await;
        }
        Err(error) => {
            tracing::warn!(%error, "knowledge_scan: cycle failed");
            record.failed(&error.to_string(), due).await;
        }
    }
}

fn joined_machine(persist: &PersistHandle) -> Option<uuid::Uuid> {
    let machine = persist.host_machine();
    if machine.is_none() {
        tracing::warn!(
            "knowledge_scan: this server has not joined mike as a machine, skipping this cycle"
        );
    }
    machine
}

async fn merge_legacy(persist: &PersistHandle, machine: uuid::Uuid) -> bool {
    let identity = crate::machine_identity::MachineIdentity {
        machine_uuid: machine,
    };
    crate::machine_identity::merge_legacy_at_startup(persist, &identity).await
}

async fn record_origins(persist: &PersistHandle, machine: uuid::Uuid) {
    match crate::workspace::checkouts::record_origins(persist, machine).await {
        Ok(mut moves) => finish_moves(persist, &mut moves).await,
        Err(error) => tracing::warn!(%error, "knowledge_scan: recording checkout remotes failed"),
    }
}

async fn finish_moves(
    persist: &PersistHandle,
    moves: &mut [crate::store::persistence::location_move::LocationMove],
) {
    use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
    if let Err(error) = persist.knowledge().finish_location_moves(moves).await {
        tracing::warn!(%error, "knowledge_scan: rewriting moved knowledge source roots failed");
    }
}

fn log_report(report: &ScanReport) {
    if !report.changed() {
        return;
    }
    tracing::info!(
        scanned = report.scanned,
        updated = report.updated,
        failed = report.failed,
        "knowledge_scan: cycle finished"
    );
}
