use std::time::Duration;

use axum::extract::{Path, State};
use uuid::Uuid;

use crate::api::workspace::channel::claim_channel_messages;
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn a_statement_waits_for_the_row(pool: &sqlx::PgPool) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                         WHERE datname = current_database() AND wait_event_type = 'Lock')",
    )
    .fetch_one(pool)
    .await?)
}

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
    let caller = tokio::spawn(claim());
    tokio::time::timeout(Duration::from_secs(5), async {
        while !a_statement_waits_for_the_row(handle.pool()).await? {
            tokio::task::yield_now().await;
        }
        anyhow::Ok(())
    })
    .await??;
    caller.abort();
    assert!(caller.await.is_err_and(|error| error.is_cancelled()));
    slow.commit().await?;

    let found = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let answer = claim()
                .await
                .map_err(|_| anyhow::anyhow!("the claim was refused"))?;
            if let Some(first) = answer.0.messages.first() {
                return Ok::<_, anyhow::Error>(first.message_uuid);
            }
            tokio::task::yield_now().await;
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
