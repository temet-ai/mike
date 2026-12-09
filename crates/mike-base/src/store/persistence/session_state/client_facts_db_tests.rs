use super::test_rows::{HOUR, session, uuid_of};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;

async fn version_of(pool: &sqlx::PgPool, session_id: i64) -> anyhow::Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT client_version FROM sessions.sessions WHERE id = $1")
            .bind(session_id)
            .fetch_one(pool)
            .await?,
    )
}

#[tokio::test]
async fn remote_control_version_fills_only_null() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let id = session(pool, fx.sentinel, HOUR).await?;
    let uuid = uuid_of(pool, id).await?;
    assert!(PersistHandle::fill_client_version(pool, uuid, "2.1.263").await?);
    assert_eq!(version_of(pool, id).await?.as_deref(), Some("2.1.263"));
    assert!(!PersistHandle::fill_client_version(pool, uuid, "2.1.300").await?);
    assert_eq!(version_of(pool, id).await?.as_deref(), Some("2.1.263"));
    fx.db.cleanup().await
}
