use bytes::Bytes;

use super::support::drain_fixture;
use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::reminders::inject::InjectBookkeeping;
use crate::state::AppState;
use crate::steerer::stage::drain;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::store::persistence::launch_repo::LaunchPersist as _;
use crate::wire::manifest::ManifestBuilder;

fn mailbox_reminder() -> SystemReminder {
    SystemReminder {
        source: ReminderSource::SessionMailbox {
            message_uuid: uuid::Uuid::new_v4(),
            from_session_uuid: None,
        },
        payload: "<system-reminder>mail</system-reminder>".to_string(),
    }
}

async fn turn(
    state: &AppState,
    session: &str,
    messages: &serde_json::Value,
) -> anyhow::Result<(Bytes, Bytes, usize)> {
    let original = Bytes::from(serde_json::to_vec(
        &serde_json::json!({ "messages": messages }),
    )?);
    let mut body = original.clone();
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
    Ok((original, body, injected.len()))
}

#[tokio::test]
async fn reminder_dispatch_mailbox_recap_call_is_not_attached_and_stays_queued()
-> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let session = uuid::Uuid::new_v4().to_string();
    state
        .store
        .write()
        .await
        .enqueue_reminder(&session, mailbox_reminder());

    let recap = serde_json::json!([{
        "role": "user",
        "content": "The user stepped away and is coming back. Recap in under 40 words: what is going on?"
    }]);
    let (original, body, injected) = turn(&state, &session, &recap).await?;

    assert_eq!(injected, 0, "recap call must receive no mail");
    assert_eq!(body, original, "recap request body must stay unchanged");
    let still_queued = state.store.read().await.peek_reminders(&session);
    assert_eq!(still_queued.len(), 1, "mail must remain queued");
    Ok(())
}

#[tokio::test]
async fn mail_waiting_at_a_compaction_goes_out_with_the_turn_after_it() -> anyhow::Result<()> {
    let Some((db, handle, pool, state, _project, _session, session, _trigger)) =
        drain_fixture().await?
    else {
        return Ok(());
    };
    handle
        .launch()
        .insert_message(
            uuid::Uuid::new_v4(),
            session.parse()?,
            None,
            "the port moved",
        )
        .await?;

    let compaction = serde_json::json!([
        {"role": "assistant", "content": [
            {"type": "tool_use", "id": "toolu_1", "name": "Read", "input": {"file_path": "a.rs"}}
        ]},
        {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_1", "content": "fn main() {}"},
            {"type": "text", "text": "CRITICAL: Respond with TEXT ONLY. Do NOT call any tools.\n\nYour task is to create a detailed summary of the conversation so far."}
        ]}
    ]);
    let (original, body, injected) = turn(&state, &session, &compaction).await?;
    assert_eq!(
        injected, 0,
        "the summary replaces the conversation, so the session never sees what this request carries"
    );
    assert_eq!(body, original);

    let next = serde_json::json!([{
        "role": "user",
        "content": "This session is being continued from a previous conversation that ran out of context."
    }]);
    let (_, body, injected) = turn(&state, &session, &next).await?;
    assert_eq!(injected, 1);
    assert!(String::from_utf8_lossy(&body).contains("the port moved"));

    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
