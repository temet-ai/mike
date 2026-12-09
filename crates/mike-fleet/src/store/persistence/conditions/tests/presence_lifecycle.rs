use super::{SeededSession, fixture, seeded_session};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;

async fn place(
    handle: &PersistHandle,
    session: &SeededSession,
    seen: &str,
    registered: &str,
    lease_expires_in: &str,
) -> anyhow::Result<()> {
    sqlx::query("UPDATE sessions.sessions SET last_seen = now() - $2::interval WHERE id = $1")
        .bind(session.row_id)
        .bind(seen)
        .execute(handle.pool())
        .await?;
    sqlx::query(
        "INSERT INTO workspace.session_registrations
             (session_id, project_id, cwd, registered_via, registered_at, lease_expires_at)
         VALUES ($1, $2, '/tmp/presence-cwd', 'mcp', now() - $3::interval, now() + $4::interval)",
    )
    .bind(session.row_id)
    .bind(session.project_id)
    .bind(registered)
    .bind(lease_expires_in)
    .execute(handle.pool())
    .await?;
    Ok(())
}

async fn live(handle: &PersistHandle, session: &SeededSession) -> anyhow::Result<bool> {
    Ok(handle
        .fleet()
        .condition_session_presence(session.uuid)
        .await?
        .ok_or_else(|| anyhow::anyhow!("session not found"))?
        .live)
}

#[tokio::test]
async fn presence_not_live_after_lease_lapse() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    place(
        &f.handle,
        &session,
        "20 minutes",
        "40 minutes",
        "-5 minutes",
    )
    .await?;
    assert!(!live(&f.handle, &session).await?);
    f.db.cleanup().await
}

#[tokio::test]
async fn fleet_seat_pre_a_live_lease_reads_live() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let session = seeded_session(&f.handle).await?;
    place(&f.handle, &session, "2 hours", "3 hours", "10 minutes").await?;
    let heartbeat: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT last_heartbeat_at FROM sessions.sessions WHERE id = $1")
            .bind(session.row_id)
            .fetch_one(f.handle.pool())
            .await?;
    assert_eq!(heartbeat, None, "a pre-A heartbeat renews only the lease");
    assert!(live(&f.handle, &session).await?);
    f.db.cleanup().await
}
