use std::time::Duration;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::analysis::{EmbeddingConfig, EmbeddingService, RerankConfig, RerankService};
use crate::mike_state::InForce;
use crate::worker_state::WorkerRecord;

#[tokio::test]
async fn running_services_applies_change_without_poll() {
    let in_force = InForce::default();
    let embedding = EmbeddingService::new(&EmbeddingConfig::default());
    let rerank = RerankService::new(&RerankConfig::default());
    let shutdown = CancellationToken::new();
    let watcher = tokio::spawn(run(
        in_force.clone(),
        embedding.clone(),
        rerank,
        shutdown.clone(),
        WorkerRecord::detached(WORKER),
    ));
    tokio::time::sleep(Duration::from_millis(20)).await;
    in_force.set_shared_for_tests("embedding.model", json!("nomic-embed-text-v1.5"));
    let applied = tokio::time::timeout(Duration::from_secs(2), async {
        while embedding.model_name() != "nomic-embed-text-v1.5" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    shutdown.cancel();
    let _ = watcher.await;
    assert!(
        applied.is_ok(),
        "the change applied on publish, well inside the old 10 s poll"
    );
}
