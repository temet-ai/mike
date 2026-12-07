use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::id_resolvers::resolve_session_id;
use crate::store::persistence::test_support::{TestDb, seed_project};

async fn shared_handle() -> anyhow::Result<Option<(PersistHandle, PersistHandle)>> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = factory.acquire().await?;
    let cached = PersistHandle::connect(&db.database_url).await?;
    let fresh = PersistHandle::connect(&db.database_url).await?;
    Ok(Some((cached, fresh)))
}

async fn seed_session(handle: &PersistHandle) -> anyhow::Result<(String, i64)> {
    let path = format!("/id-cache/{}", Uuid::new_v4());
    let project = seed_project(handle.pool(), &path).await?;
    let session = Uuid::new_v4().to_string();
    let id = resolve_session_id(handle.pool(), &session, Some(project), None).await?;
    Ok((session, id))
}

async fn delete_session(handle: &PersistHandle, id: i64) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM sessions.sessions WHERE id = $1")
        .bind(id)
        .execute(handle.pool())
        .await?;
    Ok(())
}

#[tokio::test]
async fn session_lookup_cached_hit_answers_without_the_row() -> anyhow::Result<()> {
    let Some((cached, fresh)) = shared_handle().await? else {
        return Ok(());
    };
    let (session, id) = seed_session(&cached).await?;
    assert_eq!(cached.resolve_session_db_id(&session).await?, Some(id));
    delete_session(&cached, id).await?;
    assert_eq!(cached.resolve_session_db_id(&session).await?, Some(id));
    assert_eq!(fresh.resolve_session_db_id(&session).await?, None);
    Ok(())
}

#[tokio::test]
async fn session_lookup_miss_falls_through_to_the_row() -> anyhow::Result<()> {
    let Some((cached, _)) = shared_handle().await? else {
        return Ok(());
    };
    let unknown = Uuid::new_v4();
    assert_eq!(cached.session_row_id(unknown).await?, None);
    let (session, id) = seed_session(&cached).await?;
    assert_eq!(cached.resolve_session_db_id(&session).await?, Some(id));
    Ok(())
}

#[tokio::test]
async fn session_lookup_not_a_uuid_returns_none() -> anyhow::Result<()> {
    let Some((cached, _)) = shared_handle().await? else {
        return Ok(());
    };
    assert_eq!(cached.resolve_session_db_id("not-a-uuid").await?, None);
    Ok(())
}

#[tokio::test]
async fn session_sweep_removing_rows_forgets_cached_ids() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let handle = PersistHandle::connect(&db.database_url).await?;
    let (session, id) = seed_session(&handle).await?;
    assert_eq!(handle.resolve_session_db_id(&session).await?, Some(id));
    let far_future = chrono::Utc::now() + chrono::Duration::days(3650);
    let removed = handle
        .sweep_expired_sessions(std::time::Duration::from_secs(1), far_future)
        .await?;
    assert!(removed >= 1, "the sweep must remove the seeded session");
    assert_eq!(handle.resolve_session_db_id(&session).await?, None);
    handle.pool().close().await;
    db.cleanup().await?;
    Ok(())
}
