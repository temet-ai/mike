use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::analysis::{EmbeddingService, RerankService};
use crate::state::AppState;

pub fn apply_stored_rows(
    rows: &[(String, serde_json::Value)],
    embedding: &EmbeddingService,
    rerank: &RerankService,
) -> Vec<String> {
    rows.iter()
        .filter(|(key, value)| apply_stored_row(key, value, embedding, rerank))
        .map(|(key, _)| key.clone())
        .collect()
}

fn apply_stored_row(
    key: &str,
    value: &serde_json::Value,
    embedding: &EmbeddingService,
    rerank: &RerankService,
) -> bool {
    if key.starts_with("embedding.") || key == crate::analysis::embeddings::ALLOW_REMOTE_SETTING {
        return embedding.apply_stored_setting(key, value);
    }
    if key.starts_with("rerank.") || key.starts_with("search.ranking.") {
        return rerank.apply_stored_setting(key, value);
    }
    false
}

pub const WORKER: crate::worker_state::WorkerSpec = crate::worker_state::WorkerSpec::new(
    "running_service_sync",
    crate::worker_state::Cadence::Event { backstop: None },
);

const WAITING_EVERY: Duration = Duration::from_secs(60);

pub fn spawn_running_service_sync(state: &AppState) {
    let Some(persist) = state.persist.clone() else {
        return;
    };
    let in_force = state.in_force.clone();
    let embedding = state.embedding_service();
    let rerank = state.rerank_service();
    let shutdown = state.shutdown();
    state.tracker.spawn(async move {
        let record = crate::worker_state::record(Some(&persist), WORKER).await;
        run(in_force, embedding, rerank, shutdown, record).await;
    });
}

pub async fn run(
    in_force: crate::mike_state::InForce,
    embedding: EmbeddingService,
    rerank: RerankService,
    shutdown: CancellationToken,
    record: crate::worker_state::WorkerRecord,
) {
    let mut published = in_force.subscribe();
    apply_in_force(&in_force, &embedding, &rerank, &record).await;
    loop {
        tokio::select! {
            biased;
            _ = shutdown.cancelled() => return,
            changed = published.changed() => {
                if changed.is_err() {
                    return;
                }
                apply_in_force(&in_force, &embedding, &rerank, &record).await;
            }
            () = tokio::time::sleep(WAITING_EVERY) => record.waiting(),
        }
    }
}

async fn apply_in_force(
    in_force: &crate::mike_state::InForce,
    embedding: &EmbeddingService,
    rerank: &RerankService,
    record: &crate::worker_state::WorkerRecord,
) {
    let changed = apply_stored_rows(&in_force.load().row_list(), embedding, rerank);
    log_followed(&changed);
    record
        .ran(crate::worker_state::Ran::scheduled(
            changed.is_empty(),
            crate::worker_state::DueReason::Scheduled,
        ))
        .await;
}

fn log_followed(changed: &[String]) {
    if !changed.is_empty() {
        tracing::info!(keys = ?changed, "settings: running services followed the settings in force");
    }
}

#[cfg(test)]
#[path = "running_services_watch_tests.rs"]
mod watch_tests;
