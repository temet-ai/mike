use chrono::NaiveDate;
use sqlx::PgPool;

use super::config::SemanticConfig;
use super::drift_job::DriftRun;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::semantic::NewEmbedder;
use crate::store::persistence::test_support::acquire_ephemeral_db;

const KEY: &str = "drift-job-once-a-day";

async fn streams_computed(
    persist: &PersistHandle,
    day: NaiveDate,
) -> anyhow::Result<Vec<&'static str>> {
    let Some(embedder) = persist.knowledge().current_semantic_embedder().await? else {
        anyhow::bail!("no current embedder");
    };
    let config = SemanticConfig::default();
    let run = DriftRun {
        persist,
        config: &config,
        embedder: &embedder,
        write: true,
    };
    Ok(run.day(day).await?.into_iter().map(|l| l.stream).collect())
}

#[tokio::test]
async fn drift_day_already_recorded_computes_only_missing_streams() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let pool = PgPool::connect(&db.database_url).await?;
    persist
        .knowledge()
        .insert_semantic_embedder(&NewEmbedder {
            embedder_key: KEY,
            model: "nomic-embed-text-v1.5",
            dim: 768,
            chunk_max_chars: 1024,
            prefix_version: "doc-prefix-v1",
            url: "http://127.0.0.1:11434/v1",
            canary_version: "test",
            canary_vectors: serde_json::json!({}),
            first_seen_at: chrono::Utc::now(),
        })
        .await?;
    let day = NaiveDate::from_ymd_opt(2026, 12, 1).ok_or_else(|| anyhow::anyhow!("no such day"))?;
    assert_eq!(
        streams_computed(&persist, day).await?,
        vec!["prompt", "ending", "correction"]
    );
    assert!(
        streams_computed(&persist, day).await?.is_empty(),
        "a second run for a recorded day computed the drift sums again"
    );
    sqlx::query("DELETE FROM eval.embedding_drift WHERE embedder_key = $1 AND stream = 'ending'")
        .bind(KEY)
        .execute(&pool)
        .await?;
    assert_eq!(streams_computed(&persist, day).await?, vec!["ending"]);
    pool.close().await;
    db.cleanup().await
}
