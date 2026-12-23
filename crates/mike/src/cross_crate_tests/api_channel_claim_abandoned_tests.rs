use std::time::Duration;

use axum::extract::{Path, State};
use uuid::Uuid;

use crate::api::workspace::channel::claim_channel_messages;
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn channel_claim_whose_caller_left_before_the_answer_leaves_the_mail_claimable()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let handle = db.persist().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle.clone());
    let session = Uuid::new_v4();
    let message = Uuid::new_v4();
    handle
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    handle
        .launch()
        .insert_message(message, session, None, "the schema moved")
        .await?;
    let claim = || claim_channel_messages(State(state.base.clone()), Path(session), None);

    let mut slow = handle.pool().begin().await?;
    sqlx::query("SELECT 1 FROM mailbox.messages WHERE message_uuid = $1 FOR UPDATE")
        .bind(message)
        .execute(&mut *slow)
        .await?;
    let left = tokio::time::timeout(Duration::from_millis(300), claim()).await;
    assert!(left.is_err(), "the caller gives up while the claim waits");
    slow.commit().await?;

    let found = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let answer = claim()
                .await
                .map_err(|_| anyhow::anyhow!("the claim was refused"))?;
            if let Some(first) = answer.0.messages.first() {
                return Ok::<_, anyhow::Error>(first.message_uuid);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let found = found.map_err(|_| {
        anyhow::anyhow!("the mail reads as delivered, but no session was given it")
    })??;
    assert_eq!(found, message);
    db.cleanup().await?;
    Ok(())
}
