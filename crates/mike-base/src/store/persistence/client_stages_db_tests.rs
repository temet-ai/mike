use chrono::{TimeDelta, Utc};
use uuid::Uuid;

use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn record_client_stages_twice_keeps_the_union() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let handle = db.persist().await?;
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
    let handle = db.persist().await?;
    let session = Uuid::new_v4();
    handle.record_client_stages(session, &["recall"]).await?;
    let rows = handle
        .recent_client_stages(Utc::now() + TimeDelta::minutes(5))
        .await?;
    assert!(rows.iter().all(|(id, _)| *id != session));
    db.cleanup().await
}

#[tokio::test]
async fn withdraw_ends_what_a_client_declared_in_memory_and_in_the_database() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let (session, other) = (Uuid::new_v4(), Uuid::new_v4());
    for id in [session, other] {
        crate::client_stages::declare(&id.to_string(), &["mail"]);
        crate::client_tools::announce(&id.to_string(), &["mail_tools"]);
        handle.record_client_stages(id, &["mail"]).await?;
    }
    crate::client_stages::withdraw(&handle, session).await;
    let kept: Vec<Uuid> = handle
        .recent_client_stages(Utc::now() - TimeDelta::minutes(5))
        .await?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(kept, vec![other]);
    assert!(!crate::client_stages::serves(&session.to_string(), "mail"));
    assert!(crate::client_tools::announced(&session.to_string()).is_empty());
    assert!(crate::client_stages::serves(&other.to_string(), "mail"));
    db.cleanup().await
}
