use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use std::time::Duration;

use tokio::time::{MissedTickBehavior, interval};

use crate::semantic::KnowledgeState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::search_events::{USED_BATCH, UsedPass};
use crate::worker_state::{Cadence, DueReason, Ran, WorkerRecord, WorkerSpec};

const LEASE_ROLE: &crate::worker_roles::RoleSpec = &crate::worker_roles::SEARCH_EVENTS_USED;
const PASS_INTERVAL: Duration = Duration::from_secs(120);

pub const WORKER: WorkerSpec =
    WorkerSpec::new("search_events", Cadence::Every(PASS_INTERVAL)).role(LEASE_ROLE);

pub fn spawn_search_events_worker(state: &KnowledgeState) {
    let Some(persist) = state.persist().cloned() else {
        tracing::debug!("search_events: no persistence — not spawning");
        return;
    };
    let shutdown = state.shutdown();
    state.tracker.spawn(async move {
        let record = crate::worker_state::record(Some(&persist), WORKER).await;
        let mut ticker = interval(PASS_INTERVAL);
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => run_recorded_pass(&persist, &record).await,
            }
        }
    });
    tracing::info!(
        interval_secs = PASS_INTERVAL.as_secs(),
        "search_events: used-mark worker spawned"
    );
}

pub async fn run_pass(persist: &PersistHandle) {
    run_recorded_pass(persist, &WorkerRecord::detached(WORKER)).await;
}

async fn run_recorded_pass(persist: &PersistHandle, record: &WorkerRecord) {
    if let Err(refusal) = persist
        .worker_role_admission(LEASE_ROLE, PASS_INTERVAL)
        .await
    {
        record.refused(refusal);
        return;
    }
    record.started();
    attribute_callers(persist).await;
    let ran = |empty| Ran::scheduled(empty, DueReason::Scheduled);
    match mark_used(persist).await {
        Ok(pass) => {
            record
                .ran(ran(pass.with_used == 0 && pass.finalised == 0))
                .await
        }
        Err(error) => record.failed(&error, ran(false)).await,
    }
}

async fn attribute_callers(persist: &PersistHandle) {
    if let Err(error) = persist.knowledge().attribute_search_callers().await {
        tracing::warn!(error = %error, "search_events: caller attribution failed");
    }
}

async fn mark_used(persist: &PersistHandle) -> Result<UsedPass, String> {
    match persist
        .knowledge()
        .mark_used_search_references(USED_BATCH)
        .await
    {
        Ok(pass) => {
            report(&pass);
            Ok(pass)
        }
        Err(error) => {
            tracing::warn!(error = %error, "search_events: used-mark pass failed");
            Err(error.to_string())
        }
    }
}

fn report(pass: &UsedPass) {
    if pass.with_used == 0 && pass.finalised == 0 {
        return;
    }
    tracing::info!(
        checked = pass.updated,
        with_used = pass.with_used,
        finalised = pass.finalised,
        "search_events: used marks updated"
    );
}
