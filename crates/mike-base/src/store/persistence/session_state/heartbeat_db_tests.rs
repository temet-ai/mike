use super::test_rows::{lifecycle, register};
use crate::store::persistence::project_state::fixture::Fixture;

#[tokio::test]
async fn heartbeat_sets_last_heartbeat_not_last_seen() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let session = uuid::Uuid::new_v4();
    let id = register(&fx.handle, session).await?;
    sqlx::query(
        "UPDATE sessions.sessions
            SET last_seen = now() - interval '2 hours',
                last_heartbeat_at = now() - interval '1 hour'
          WHERE id = $1",
    )
    .bind(id)
    .execute(fx.handle.pool())
    .await?;
    fx.handle.renew_workspace_lease(session).await?;
    let (seen_old, beat_new): (bool, bool) = sqlx::query_as(
        "SELECT last_seen < now() - interval '119 minutes',
                last_heartbeat_at > now() - interval '1 minute'
           FROM sessions.sessions WHERE id = $1",
    )
    .bind(id)
    .fetch_one(fx.handle.pool())
    .await?;
    assert!(seen_old, "a heartbeat never moves last_seen");
    assert!(beat_new, "a heartbeat sets last_heartbeat_at");
    assert_eq!(lifecycle(fx.handle.pool(), id).await?.0, "open");
    fx.db.cleanup().await
}

#[tokio::test]
async fn registration_sets_last_heartbeat() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let id = register(&fx.handle, uuid::Uuid::new_v4()).await?;
    let beat: bool = sqlx::query_scalar(
        "SELECT last_heartbeat_at > now() - interval '1 minute' FROM sessions.sessions WHERE id = $1",
    )
    .bind(id)
    .fetch_one(fx.handle.pool())
    .await?;
    assert!(beat);
    fx.db.cleanup().await
}
