use std::time::Duration;

use super::support::{drain_fixture, user_turn_body};
use crate::extract::request::TurnOrigin;
use crate::reminders::inject::InjectBookkeeping;
use crate::startup::run_mailbox_reload;
use crate::state::AppState;
use crate::steerer::stage::drain;
use crate::store::models::RequestId;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::wire::manifest::ManifestBuilder;

const MAIL: &str = "the schema changed under you";

async fn mail_claimed_and_never_sent(
    handle: &PersistHandle,
    recipient: uuid::Uuid,
) -> anyhow::Result<uuid::Uuid> {
    let message = uuid::Uuid::new_v4();
    handle
        .launch()
        .insert_message(message, recipient, None, MAIL)
        .await?;
    assert!(handle.launch().claim_message(message).await?);
    Ok(message)
}

async fn six_minutes_pass(handle: &PersistHandle, message: uuid::Uuid) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE mailbox.messages
            SET claimed_at = claimed_at - interval '6 minutes',
                queued_at = queued_at - interval '6 minutes'
          WHERE message_uuid = $1",
    )
    .bind(message)
    .execute(handle.pool())
    .await?;
    Ok(())
}

async fn next_turn(state: &AppState, session: &str) -> (usize, String) {
    let mut body = user_turn_body();
    let mut filtered_stored = None;
    let mut filter_applied = false;
    let mut manifest = ManifestBuilder::new("test".to_string());
    let mut bk = InjectBookkeeping {
        post_filter_body: &mut body,
        filtered_stored: &mut filtered_stored,
        filter_applied: &mut filter_applied,
        request_id: RequestId::next(),
    };
    let injected = drain(state, session, &TurnOrigin::Primary, &mut bk, &mut manifest).await;
    (injected.len(), String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn drain_mail_claimed_before_a_restart_is_delivered_after_the_reload() -> anyhow::Result<()> {
    let Some((db, handle, pool, state, _project, _session, session_uuid, _trigger)) =
        drain_fixture().await?
    else {
        return Ok(());
    };
    let message = mail_claimed_and_never_sent(&handle, session_uuid.parse()?).await?;
    six_minutes_pass(&handle, message).await?;

    run_mailbox_reload(&state).await;

    let (injected, body) = next_turn(&state, &session_uuid).await;
    assert_eq!(
        injected, 1,
        "a message whose claim was never followed by a delivery must reach its recipient"
    );
    assert!(body.contains(MAIL));
    let (injected, _) = next_turn(&state, &session_uuid).await;
    assert_eq!(injected, 0, "and reach it once");

    pool.close().await;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn drain_mail_claimed_just_before_a_restart_is_delivered_once_the_reaper_runs()
-> anyhow::Result<()> {
    let Some((db, handle, pool, state, _project, _session, session_uuid, _trigger)) =
        drain_fixture().await?
    else {
        return Ok(());
    };
    let message = mail_claimed_and_never_sent(&handle, session_uuid.parse()?).await?;
    run_mailbox_reload(&state).await;
    let (injected, _) = next_turn(&state, &session_uuid).await;
    assert_eq!(
        injected, 0,
        "a claim seconds old can be another machine delivering the message now"
    );

    six_minutes_pass(&handle, message).await?;
    crate::mailbox_reaper::spawn_mailbox_reaper(&state);
    let delivered = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let (injected, body) = next_turn(&state, &session_uuid).await;
            if injected > 0 {
                return body;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    state.shutdown().cancel();
    assert!(
        delivered.is_ok_and(|body| body.contains(MAIL)),
        "no later boot comes to a proxy that stays up, so the reaper frees the message"
    );

    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
