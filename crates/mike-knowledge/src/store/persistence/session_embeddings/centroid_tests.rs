use chrono::Utc;
use uuid::Uuid;

use super::SessionEmbeddingWrite;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::operator_turns::vector_to_text_literal;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

const MODEL: &str = "centroid-test-model";

fn unit(degrees: f32) -> Vec<f32> {
    let mut vector = vec![0.0_f32; 768];
    vector[0] = degrees.to_radians().cos();
    vector[1] = degrees.to_radians().sin();
    vector
}

async fn session(
    persist: &PersistHandle,
    project: i64,
    overview: f32,
    chunks: &[f32],
) -> anyhow::Result<Uuid> {
    let uuid = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(uuid)
    .bind(project)
    .execute(persist.pool())
    .await?;
    seed_session_turns(persist.pool(), &uuid.to_string(), project, 1).await?;
    let vectors: Vec<String> = chunks
        .iter()
        .map(|degrees| vector_to_text_literal(&unit(*degrees)))
        .collect();
    sqlx::query(
        "INSERT INTO memory.operator_turn_chunks
             (turn_id, chunk_idx, chunk_role_id, chunk_text, chunk_embedding, embedding_model)
         SELECT t.id, c.at::int, r.id, 'work', c.vector::vector, $3
           FROM memory.operator_turns t
           JOIN sessions.sessions s ON s.id = t.session_id
           JOIN memory.chunk_roles r ON r.code = 'prompt'
           CROSS JOIN unnest($2::text[]) WITH ORDINALITY AS c(vector, at)
          WHERE s.session_uuid = $1",
    )
    .bind(uuid)
    .bind(&vectors)
    .bind(MODEL)
    .execute(persist.pool())
    .await?;
    persist
        .knowledge()
        .upsert_session_embedding(SessionEmbeddingWrite {
            session_id: uuid,
            embedding: &unit(overview),
            model: MODEL,
            source: "overview",
            chunk_count: i32::try_from(chunks.len())?,
            source_updated_at: Utc::now(),
        })
        .await?;
    Ok(uuid)
}

#[tokio::test]
async fn nearest_sessions_by_centroid_compares_the_mean_of_the_turn_chunks() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_shared().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/centroid/{}", Uuid::new_v4())).await?;
    let judged = session(&persist, project, 0.0, &[0.0]).await?;
    let near = session(&persist, project, 120.0, &[10.0, 30.0]).await?;
    let nearer = session(&persist, project, 90.0, &[5.0]).await?;
    session(&persist, project, 0.0, &[120.0]).await?;
    session(&persist, project, 0.0, &[]).await?;

    let found = persist
        .knowledge()
        .nearest_sessions_by_centroid(judged, 5, 0.5)
        .await?;

    let ids: Vec<Uuid> = found.iter().map(|n| n.session_id).collect();
    assert_eq!(ids, [nearer, near]);
    let expected = f64::from(20.0_f32.to_radians().cos());
    assert!((found[1].similarity - expected).abs() < 1e-3, "{found:?}");
    db.cleanup().await
}

#[tokio::test]
async fn thread_vectors_migration_drops_the_columns_and_clears_only_centroids_of_the_rollout()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_isolated().await?;
    let persist = db.persist().await?;
    let pool = persist.pool();
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT table_name || '.' || column_name FROM information_schema.columns
          WHERE table_schema = 'work' AND table_name IN ('thread_state', 'thread_acceptance_criteria')
            AND column_name IN ('embedding', 'embedding_model', 'embedded_at')",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(left, Vec::<String>::new());

    let project = seed_project(pool, "/centroid/rollout").await?;
    let before = session(&persist, project, 0.0, &[10.0]).await?;
    let during = session(&persist, project, 0.0, &[20.0]).await?;
    sqlx::query(
        "UPDATE memory.session_embeddings e
            SET embedded_at = m.installed_on
                + CASE WHEN e.session_id = $1 THEN interval '-1 hour' ELSE interval '1 hour' END
           FROM public._sqlx_migrations m WHERE m.version = 20261231228000",
    )
    .bind(before)
    .execute(pool)
    .await?;
    // mike-keep: rust-sql-from-string include_str! puts the migration file in at compile time, and raw_sql is needed because it holds several statements
    sqlx::raw_sql(include_str!(
        "../../../../../mike-base/src/store/persistence/migrations/20261231229400_thread_tables_hold_no_vectors.sql"
    ))
    .execute(pool)
    .await?;
    let kept: Vec<Uuid> = sqlx::query_scalar(
        "SELECT session_id FROM memory.session_embeddings WHERE centroid IS NOT NULL",
    )
    .fetch_all(pool)
    .await?;
    assert_eq!(kept, [before]);

    let filled = persist
        .knowledge()
        .fill_session_centroids(MODEL, 500)
        .await?;
    assert_eq!(filled, 1);
    let missing: Vec<Uuid> = sqlx::query_scalar(
        "SELECT session_id FROM memory.session_embeddings WHERE centroid IS NULL AND session_id = $1",
    )
    .bind(during)
    .fetch_all(pool)
    .await?;
    assert_eq!(missing, Vec::<Uuid>::new());
    db.cleanup().await
}
