use std::time::Duration;

use super::support::{drain_fixture, user_turn_body};
use crate::extract::request::TurnOrigin;
use crate::reminders::inject::InjectBookkeeping;
use crate::startup::{
    CLAIMS_ARE_OLD_AFTER, release_unjudged_mail, reload_once_claims_are_old, run_mailbox_reload,
};
use crate::state::AppState;
use crate::steerer::stage::drain;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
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
    assert!(state.tracker.is_empty(), "no claim is too young to judge");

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
    assert_eq!(state.tracker.len(), 1, "the boot looks again later");
    assert!(CLAIMS_ARE_OLD_AFTER > Duration::from_secs(5 * 60));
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

#[tokio::test]
async fn mail_held_for_the_next_turn_is_queued_by_the_reload_at_boot() -> anyhow::Result<()> {
    let Some((db, handle, pool, state, _project, _session, session_uuid, _trigger)) =
        drain_fixture().await?
    else {
        return Ok(());
    };
    handle
        .launch()
        .insert_message(uuid::Uuid::new_v4(), session_uuid.parse()?, None, MAIL)
        .await?;
    sqlx::query("UPDATE mailbox.messages SET held_until_turn = true")
        .execute(handle.pool())
        .await?;

    run_mailbox_reload(&state).await;

    let queued = state.store.read().await.peek_reminders(&session_uuid);
    assert_eq!(
        queued.len(),
        1,
        "with a live channel no other path brings held mail to its seat"
    );

    pool.close().await;
    db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn reload_of_claims_too_young_at_boot_queues_what_was_never_delivered_and_nothing_else()
-> anyhow::Result<()> {
    let Some((db, handle, pool, state, _project, _session, session_uuid, _trigger)) =
        drain_fixture().await?
    else {
        return Ok(());
    };
    let recipient = session_uuid.parse()?;
    let abandoned = mail_claimed_and_never_sent(&handle, recipient).await?;
    let delivered = mail_claimed_and_never_sent(&handle, recipient).await?;
    let held = mail_claimed_and_never_sent(&handle, recipient).await?;
    let queued_already = mail_claimed_and_never_sent(&handle, recipient).await?;
    let in_flight = handle.launch().fetch_claims_in_flight().await?;
    assert_eq!(in_flight.len(), 4);
    let from_mike = SystemReminder {
        payload: "Mail from mike".to_owned(),
        source: ReminderSource::SessionMailbox {
            message_uuid: queued_already,
            from_session_uuid: None,
        },
    };
    state
        .store
        .write()
        .await
        .enqueue_reminder(&session_uuid, from_mike);
    let written_later = uuid::Uuid::new_v4();
    handle
        .launch()
        .insert_message(written_later, recipient, None, "written after the boot")
        .await?;
    handle
        .launch()
        .stamp_mailbox_sent_without_request(delivered)
        .await?;
    sqlx::query("UPDATE mailbox.messages SET held_until_turn = true WHERE message_uuid = $1")
        .bind(held)
        .execute(handle.pool())
        .await?;
    for message in [abandoned, delivered, held, queued_already] {
        six_minutes_pass(&handle, message).await?;
    }

    reload_once_claims_are_old(&state, in_flight, Duration::ZERO);

    let queued = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let queued = state.store.read().await.peek_reminders(&session_uuid);
            if queued.len() > 1 {
                return queued;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await?;
    let messages: Vec<_> = queued
        .iter()
        .map(|reminder| match &reminder.source {
            ReminderSource::SessionMailbox { message_uuid, .. } => Some(*message_uuid),
            _ => None,
        })
        .collect();
    assert_eq!(messages, [Some(queued_already), Some(abandoned)]);
    assert_eq!(
        queued[0].payload, "Mail from mike",
        "a copy that is queued already keeps its sender"
    );

    pool.close().await;
    db.cleanup().await?;
    Ok(())
}

async fn held_messages(handle: &PersistHandle) -> anyhow::Result<Vec<uuid::Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT message_uuid FROM mailbox.messages WHERE held_until_turn ORDER BY id",
    )
    .fetch_all(handle.pool())
    .await?)
}

#[tokio::test]
async fn mail_whose_wake_check_was_cut_short_is_released_at_boot_and_judged_mail_stays_held()
-> anyhow::Result<()> {
    let Some((db, handle, pool, state, _project, _session, session_uuid, _trigger)) =
        drain_fixture().await?
    else {
        return Ok(());
    };
    let recipient = session_uuid.parse()?;
    let [cut_short, judged, young] = [(); 3].map(|()| uuid::Uuid::new_v4());
    for message in [cut_short, judged, young] {
        handle
            .launch()
            .insert_message(message, recipient, None, MAIL)
            .await?;
    }
    sqlx::query("UPDATE mailbox.messages SET held_until_turn = true")
        .execute(handle.pool())
        .await?;
    sqlx::query(
        "INSERT INTO decisions.records
             (point, mode, question_set, question_set_hash, model_requested, state, questions,
              request_body, outcome, applied, message_uuid)
         VALUES ('fleet_wake_check', 'on', 'fleet_wake_check_v1', 'hash', 'jev', '{}', '{}',
                 '{}', 'ok', 'held', $1)",
    )
    .bind(judged)
    .execute(handle.pool())
    .await?;

    for message in [cut_short, judged] {
        six_minutes_pass(&handle, message).await?;
    }

    release_unjudged_mail(&state, &handle, Duration::from_secs(2)).await;
    assert_eq!(
        held_messages(&handle).await?,
        [judged, young],
        "another machine can be checking mail that is seconds old"
    );

    six_minutes_pass(&handle, young).await?;
    tokio::time::timeout(Duration::from_secs(10), async {
        while held_messages(&handle).await? != [judged] {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        anyhow::Ok(())
    })
    .await??;

    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
