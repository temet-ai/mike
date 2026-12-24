use super::knowledge::{model_keys, sweep};
use super::knowledge_tests::{breaker, embedding_server, vector};
use crate::analysis::EmbeddingService;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::{
    PersistHandle,
    project_knowledge::{KnowledgeQuery, ProjectIdentity},
    test_support::acquire_ephemeral_db,
    work_threads::{CheckpointInput, MetaUpdate, StateFields},
};
use uuid::Uuid;

const SLUG: &str = "cormorant-adapter";

async fn checkpoint(
    handle: &PersistHandle,
    project: &ProjectIdentity,
    tldr: &str,
) -> anyhow::Result<()> {
    handle
        .launch()
        .checkpoint_work_thread(
            project.id,
            &CheckpointInput {
                slug: SLUG,
                tldr,
                state: StateFields {
                    where_we_are: "The second key is wired",
                    decisions: "Keep one key per adapter",
                    ..StateFields::default()
                },
                session_uuid: None,
                commit_sha: None,
                contribution: None,
                meta: MetaUpdate {
                    title: Some("Cormorant adapter"),
                    acceptance_criteria: Some("A lost key does not stop the adapter"),
                    ..MetaUpdate::default()
                },
            },
        )
        .await?;
    Ok(())
}

async fn embedded_text(
    handle: &PersistHandle,
    service: &EmbeddingService,
) -> anyhow::Result<String> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(string_agg(c.body, '' ORDER BY c.ordinal), '')
           FROM memory.knowledge_embedding_state e
           JOIN memory.knowledge_embedding_chunks c ON c.state_id = e.id
           JOIN memory.knowledge_items i ON i.id = e.item_id AND NOT i.needs_embedding
          WHERE e.source_kind = 'work_thread' AND e.model_key = $1 AND e.completed_at IS NOT NULL",
    )
    .bind(model_keys(service).current())
    .fetch_one(handle.pool())
    .await?)
}

#[tokio::test]
async fn work_thread_semantic_checkpoint_is_embedded_by_the_next_sweep() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = handle
        .knowledge()
        .define_knowledge_project("Threads", Uuid::new_v4())
        .await?;
    let (_server, service) = embedding_server().await;

    checkpoint(&handle, &project, "The adapter retries twice").await?;
    sweep(&handle, &service, &mut breaker()).await?;
    let first = embedded_text(&handle, &service).await?;
    for part in [
        "The adapter retries twice",
        "The second key is wired",
        "Keep one key per adapter",
        "A lost key does not stop the adapter",
    ] {
        assert!(first.contains(part), "{part:?} is not in {first:?}");
    }

    checkpoint(&handle, &project, "The adapter gives up at once").await?;
    assert_eq!(embedded_text(&handle, &service).await?, "");
    sweep(&handle, &service, &mut breaker()).await?;
    let second = embedded_text(&handle, &service).await?;
    assert!(second.contains("gives up at once"), "{second:?}");
    assert!(!second.contains("retries twice"), "{second:?}");
    db.cleanup().await
}

#[tokio::test]
async fn work_thread_semantic_query_in_other_words_returns_the_thread() -> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    let project = handle
        .knowledge()
        .define_knowledge_project("Threads", Uuid::new_v4())
        .await?;
    checkpoint(&handle, &project, "The adapter retries twice").await?;
    let (_server, service) = embedding_server().await;
    sweep(&handle, &service, &mut breaker()).await?;
    let query = KnowledgeQuery {
        project: project.project_uuid.to_string(),
        query: "unrelated wording".into(),
        kind: Some("work_thread".into()),
        ..Default::default()
    };

    let by_words = handle.knowledge().search_project_knowledge(&query).await?;
    assert_eq!(by_words["items"].as_array().map(Vec::len), Some(0));

    let meaning = (
        crate::store::operator_turns::vector_to_text_literal(&vector()),
        model_keys(&service),
        service.model_name(),
    );
    let found = handle
        .knowledge()
        .search_project_knowledge_hybrid(&query, Some(&meaning))
        .await?;
    assert_eq!(found["items"].as_array().map(Vec::len), Some(1), "{found}");
    let item = &found["items"][0];
    assert_eq!(item["reference"], format!("work_thread:{SLUG}"));
    assert_eq!(item["source_kind"], "work_thread");
    assert!(item["semantic_rank"].as_f64().unwrap_or(0.0) > 0.9);
    db.cleanup().await
}
