use uuid::Uuid;

use crate::store::persistence::PersistError;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::{TEST_HOST_MACHINE, TestDb};

async fn session_rows(
    handle: &crate::store::persistence::PersistHandle,
    session: Uuid,
) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn pin_unknown_session_is_404_and_inserts_nothing() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_shared().await?;
    let handle = db.persist().await?;
    let session = Uuid::new_v4();
    let pinned = handle.launch().pin_session(&session.to_string()).await;
    let Err(error) = pinned else {
        anyhow::bail!("pinning an unknown session succeeded");
    };
    assert!(matches!(error, PersistError::SessionNotFound(_)));
    let ttl = handle
        .launch()
        .set_session_ttl(
            &session.to_string(),
            Some(std::time::Duration::from_secs(60)),
        )
        .await;
    assert!(matches!(ttl, Err(PersistError::SessionNotFound(_))));
    assert_eq!(session_rows(&handle, session).await?, 0);
    Ok(())
}

#[tokio::test]
async fn notebook_session_has_machine() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire_shared().await?;
    let handle = db.persist().await?;
    let session = Uuid::new_v4();
    let id = handle
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    let machine: Option<Uuid> =
        sqlx::query_scalar("SELECT machine_uuid FROM sessions.sessions WHERE id = $1")
            .bind(id)
            .fetch_one(handle.pool())
            .await?;
    assert_eq!(machine, Some(TEST_HOST_MACHINE));
    handle.launch().pin_session(&session.to_string()).await?;
    Ok(())
}
