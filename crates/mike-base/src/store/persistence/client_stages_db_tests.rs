use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn record_client_stages_twice_keeps_the_union() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let session = Uuid::new_v4();
    handle
        .record_client_stages(session, &["self_identity", "reminders"])
        .await?;
    handle
        .record_client_stages(session, &["reminders", "git_read_hint"])
        .await?;
    let rows = handle
        .recent_client_stages(Utc::now() - TimeDelta::minutes(5))
        .await?;
    let stages = rows
        .into_iter()
        .find(|(id, _)| *id == session)
        .map(|(_, stages)| stages)
        .ok_or_else(|| anyhow::anyhow!("no row for the session"))?;
    assert_eq!(stages, vec!["git_read_hint", "reminders", "self_identity"]);
    db.cleanup().await
}

#[tokio::test]
async fn recent_client_stages_leaves_out_rows_older_than_since() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let session = Uuid::new_v4();
    handle.record_client_stages(session, &["recall"]).await?;
    let rows = handle
        .recent_client_stages(Utc::now() + TimeDelta::minutes(5))
        .await?;
    assert!(rows.iter().all(|(id, _)| *id != session));
    db.cleanup().await
}
