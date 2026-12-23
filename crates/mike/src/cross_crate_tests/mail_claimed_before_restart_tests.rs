use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn mail_claimed_and_not_sent_before_a_restart_can_be_delivered_after_the_reload()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let session = Uuid::new_v4();
    persist
        .launch()
        .ensure_session_exists(&session.to_string())
        .await?;
    let message = Uuid::new_v4();
    persist
        .launch()
        .insert_message(message, session, None, "claimed, then mike stopped")
        .await?;
    sqlx::query(
        "UPDATE mailbox.messages SET claimed_at = now() - interval '1 hour'
          WHERE message_uuid = $1",
    )
    .bind(message)
    .execute(persist.pool())
    .await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    crate::startup::run_mailbox_reload(&state).await;
    assert!(
        persist.launch().claim_message(message).await?,
        "the reload queued mail that no drain can claim, so it is never delivered"
    );
    db.cleanup().await
}
