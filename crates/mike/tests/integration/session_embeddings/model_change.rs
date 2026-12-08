use crate::test_db;
use mike::store::persistence::knowledge_repo::KnowledgePersist as _;

use super::fixtures::{
    make_pool_and_persist, planar_unit, seed_chunk, seed_chunk_of_model, seed_project,
    seed_session, seed_turn, set_session_overview,
};
use chrono::{Duration as ChronoDuration, SubsecRound, Utc};
use mike::store::persistence::PersistHandle;
use mike::store::persistence::session_embeddings::SessionEmbeddingWrite;
use test_db::TestDb;
use uuid::Uuid;

async fn store_vector(
    persist: &PersistHandle,
    session_id: Uuid,
    angle: f32,
    model: &str,
) -> anyhow::Result<()> {
    persist
        .knowledge()
        .upsert_session_embedding(SessionEmbeddingWrite {
            session_id,
            embedding: &planar_unit(angle),
            model,
            source: "centroid",
            chunk_count: 1,
            source_updated_at: Utc::now().trunc_subsecs(6) + ChronoDuration::hours(1),
        })
        .await?;
    Ok(())
}

#[tokio::test]
async fn list_sessions_needing_embedding_with_a_vector_of_another_model_lists_it()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping vector_of_another_model_lists_it");
        return Ok(());
    };
    let test_db = factory.acquire_isolated().await?;
    let (pool, persist) = make_pool_and_persist(&test_db.database_url).await?;
    let project_id = seed_project(&pool, "model-change-list").await?;
    let now = Utc::now().trunc_subsecs(6);

    let (current_pk, current_uuid) = seed_session(&pool, project_id, None, now).await?;
    let current_turn = seed_turn(&pool, current_pk, project_id).await?;
    seed_chunk(&pool, current_turn, 0, &planar_unit(0.0), now).await?;
    store_vector(&persist, current_uuid, 0.0, "test-model").await?;

    let (stale_pk, stale_uuid) = seed_session(&pool, project_id, None, now).await?;
    let stale_turn = seed_turn(&pool, stale_pk, project_id).await?;
    seed_chunk(&pool, stale_turn, 0, &planar_unit(0.0), now).await?;
    store_vector(&persist, stale_uuid, 0.0, "old-model").await?;

    let (orphan_pk, orphan_uuid) = seed_session(&pool, project_id, None, now).await?;
    let orphan_turn = seed_turn(&pool, orphan_pk, project_id).await?;
    seed_chunk_of_model(&pool, orphan_turn, 0, &planar_unit(0.0), now, "old-model").await?;

    let (overview_pk, overview_uuid) = seed_session(&pool, project_id, None, now).await?;
    let overview_turn = seed_turn(&pool, overview_pk, project_id).await?;
    seed_chunk_of_model(&pool, overview_turn, 0, &planar_unit(0.0), now, "old-model").await?;
    set_session_overview(&pool, overview_pk, "an overview to embed", now).await?;

    let mut listed: Vec<Uuid> = persist
        .knowledge()
        .list_sessions_needing_embedding(10, "test-model")
        .await?
        .into_iter()
        .map(|c| c.session_id)
        .collect();
    listed.sort();
    let mut expected = vec![stale_uuid, overview_uuid];
    expected.sort();
    assert_eq!(
        listed, expected,
        "the old-model vector and the overview session are listed; the current vector and the \
         session with only old-model chunks and no overview are not"
    );
    assert!(!listed.contains(&current_uuid));
    assert!(!listed.contains(&orphan_uuid));

    pool.close().await;
    test_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn delete_session_embedding_of_other_model_keeps_the_current_models_vector()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping delete_session_embedding_of_other_model");
        return Ok(());
    };
    let test_db = factory.acquire_shared().await?;
    let (pool, persist) = make_pool_and_persist(&test_db.database_url).await?;
    let project_id =
        seed_project(&pool, &format!("model-change-delete-{}", Uuid::new_v4())).await?;
    let now = Utc::now().trunc_subsecs(6);
    let (_, old_uuid) = seed_session(&pool, project_id, None, now).await?;
    let (_, current_uuid) = seed_session(&pool, project_id, None, now).await?;
    store_vector(&persist, old_uuid, 0.0, "old-model").await?;
    store_vector(&persist, current_uuid, 0.0, "test-model").await?;

    let knowledge = persist.knowledge();
    assert_eq!(
        knowledge
            .delete_session_embedding_of_other_model(old_uuid, "test-model")
            .await?,
        1
    );
    assert_eq!(
        knowledge
            .delete_session_embedding_of_other_model(current_uuid, "test-model")
            .await?,
        0
    );
    assert!(
        knowledge
            .session_embedding_status(old_uuid)
            .await?
            .is_none()
    );
    assert!(
        knowledge
            .session_embedding_status(current_uuid)
            .await?
            .is_some()
    );

    pool.close().await;
    test_db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn similarity_and_project_centroids_with_vectors_of_another_model_leave_them_out()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping vectors_of_another_model_leave_them_out");
        return Ok(());
    };
    let test_db = factory.acquire_isolated().await?;
    let (pool, persist) = make_pool_and_persist(&test_db.database_url).await?;
    let mixed = seed_project(&pool, "model-change-mixed").await?;
    let stale = seed_project(&pool, "model-change-stale").await?;
    let now = Utc::now().trunc_subsecs(6);

    let (_, a) = seed_session(&pool, mixed, None, now).await?;
    let (_, b) = seed_session(&pool, mixed, None, now).await?;
    let (_, old) = seed_session(&pool, mixed, None, now).await?;
    let (_, stale_session) = seed_session(&pool, stale, None, now).await?;
    store_vector(&persist, a, 0.0, "test-model").await?;
    store_vector(&persist, b, 10.0, "test-model").await?;
    store_vector(&persist, old, 1.0, "old-model").await?;
    store_vector(&persist, stale_session, 0.0, "old-model").await?;
    sqlx::query(
        "INSERT INTO memory.project_embeddings
            (project_id, embedding, embedding_model, session_count, embedded_at)
         VALUES ($1, $2::text::vector, 'old-model', 1, now() + interval '1 day')",
    )
    .bind(stale)
    .bind(super::fixtures::vec_literal(&planar_unit(0.0)))
    .execute(&pool)
    .await?;

    let knowledge = persist.knowledge();
    let near: Vec<Uuid> = knowledge
        .nearest_sessions(a, 10, false, 0.0)
        .await?
        .into_iter()
        .map(|n| n.session_id)
        .collect();
    assert_eq!(
        near,
        vec![b],
        "the old-model vectors are not compared with a"
    );

    assert_eq!(knowledge.refresh_project_centroids("test-model").await?, 1);
    let rows: Vec<(i64, String, i32)> = sqlx::query_as(
        "SELECT project_id, embedding_model, session_count
           FROM memory.project_embeddings
          WHERE project_id = ANY($1)
          ORDER BY project_id",
    )
    .bind(vec![mixed, stale])
    .fetch_all(&pool)
    .await?;
    assert_eq!(
        rows,
        vec![(mixed, "test-model".to_owned(), 2)],
        "the mixed project averages its two current vectors; the project with only old-model \
         vectors loses its old-model centroid"
    );

    pool.close().await;
    test_db.cleanup().await?;
    Ok(())
}
