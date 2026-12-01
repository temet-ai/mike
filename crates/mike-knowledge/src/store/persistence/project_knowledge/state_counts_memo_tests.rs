use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use std::time::Duration;

use super::memos::STATE_COUNTS_LIFETIME;
use super::{KnowledgeEmbeddingSource, ModelKeys};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};

struct Fixture {
    db: TestDbHandle,
    handle: PersistHandle,
}

async fn fixture() -> anyhow::Result<Fixture> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = PersistHandle::connect(&db.database_url).await?;
    Ok(Fixture { db, handle })
}

fn fetched(handle: &PersistHandle) -> usize {
    handle.knowledge().knowledge_memos().state_counts_fetched()
}

fn source() -> KnowledgeEmbeddingSource {
    KnowledgeEmbeddingSource {
        item_id: -1,
        changed_at: chrono::Utc::now(),
        reference: "artifact:1".into(),
        source_kind: "artifact".into(),
        source_id: 1,
        project_id: None,
        label: "artifact".into(),
        name: String::new(),
        header: "artifact".into(),
        body: "text".into(),
    }
}

#[tokio::test]
async fn state_counts_repeated_with_no_write_run_the_count_once() -> anyhow::Result<()> {
    let fx = fixture().await?;
    let keys = ModelKeys::only("model-a");
    let knowledge = fx.handle.knowledge();

    let first = knowledge.remembered_knowledge_state_counts(&keys).await?;
    let second = knowledge.remembered_knowledge_state_counts(&keys).await?;
    let direct = knowledge.knowledge_embedding_state_counts(&keys).await?;

    assert_eq!(first, second);
    assert_eq!(first, direct);
    assert_eq!(fetched(&fx.handle), 1);
    fx.db.cleanup().await
}

#[tokio::test]
async fn state_counts_after_a_knowledge_write_are_counted_again() -> anyhow::Result<()> {
    let fx = fixture().await?;
    let keys = ModelKeys::only("model-a");
    let knowledge = fx.handle.knowledge();
    knowledge.remembered_knowledge_state_counts(&keys).await?;

    knowledge
        .fail_knowledge_embedding(&source(), "model-a", "embedder down")
        .await?;
    knowledge.remembered_knowledge_state_counts(&keys).await?;

    assert_eq!(fetched(&fx.handle), 2);
    fx.db.cleanup().await
}

#[tokio::test]
async fn state_counts_are_counted_again_only_after_the_lifetime() -> anyhow::Result<()> {
    let fx = fixture().await?;
    let keys = ModelKeys::only("model-a");
    let knowledge = fx.handle.knowledge();
    knowledge.remembered_knowledge_state_counts(&keys).await?;

    knowledge
        .knowledge_memos()
        .advance_all(STATE_COUNTS_LIFETIME - Duration::from_secs(1));
    knowledge.remembered_knowledge_state_counts(&keys).await?;
    assert_eq!(fetched(&fx.handle), 1);

    knowledge
        .knowledge_memos()
        .advance_all(Duration::from_secs(2));
    knowledge.remembered_knowledge_state_counts(&keys).await?;
    assert_eq!(fetched(&fx.handle), 2);
    fx.db.cleanup().await
}

#[tokio::test]
async fn state_counts_for_another_model_are_counted_separately() -> anyhow::Result<()> {
    let fx = fixture().await?;
    let knowledge = fx.handle.knowledge();

    knowledge
        .remembered_knowledge_state_counts(&ModelKeys::only("model-a"))
        .await?;
    knowledge
        .remembered_knowledge_state_counts(&ModelKeys::only("model-b"))
        .await?;

    assert_eq!(fetched(&fx.handle), 2);
    fx.db.cleanup().await
}
