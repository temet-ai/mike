use bytes::Bytes;

use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::proxy::engine::carried::CarriedReminders;
use crate::reminders::appender::append_block_to_last_user_message;
use crate::reminders::inject::InjectBookkeeping;
use crate::state::AppState;
use crate::steerer::stage::drain;
use crate::store::models::{ReminderSource, RequestId, SystemReminder};
use crate::wire::manifest::{ManifestBuilder, StageOutcome};

use super::support::{
    drain_fixture, reverted_row, seed_intervention, seed_request_row, steerer_reminder,
    user_turn_body,
};

#[tokio::test]
async fn drain_reminder_the_message_already_carries_is_confirmed_but_not_added_again()
-> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let steer = steerer_reminder(uuid::Uuid::new_v4());
    let replayed = append_block_to_last_user_message(&user_turn_body(), &steer.payload)
        .map_err(|e| anyhow::anyhow!("append: {e:?}"))?;
    let mut body = Bytes::from(replayed);
    let before = body.clone();
    let mut filtered_stored = None;
    let mut filter_applied = false;
    let mut manifest = ManifestBuilder::new("test".to_string());
    state.store.write().await.enqueue_reminder(&session, steer);

    let to_confirm = drain(
        &state,
        &session,
        &TurnOrigin::Primary,
        &mut InjectBookkeeping {
            post_filter_body: &mut body,
            filtered_stored: &mut filtered_stored,
            filter_applied: &mut filter_applied,
            request_id: RequestId::next(),
        },
        &mut manifest,
    )
    .await;

    assert_eq!(body, before);
    assert_eq!(to_confirm.len(), 1);
    assert!(state.store.read().await.peek_reminders(&session).is_empty());
    let manifest = manifest.finish("test".to_string());
    let entry = &manifest.stages[0];
    assert_eq!(entry.outcome, StageOutcome::Unchanged);
    assert_eq!(entry.reason_code, "steerer_already_in_message");
    assert_eq!(entry.resolved_parameters["already_in_message"], 1);
    Ok(())
}

#[tokio::test]
async fn drain_reminder_superseded_by_the_prompt_that_carries_it_is_confirmed() -> anyhow::Result<()>
{
    let Some((db, handle, pool, state, project_id, session_id, session, trigger)) =
        drain_fixture().await?
    else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let expires = chrono::Utc::now() + chrono::Duration::minutes(10);
    let intervention = seed_intervention(&handle, &pool, session_id, trigger, expires).await?;
    seed_request_row(&pool, project_id, session_id, "q").await?;
    let steer = steerer_reminder(intervention);
    let mut body = Bytes::from(
        append_block_to_last_user_message(&user_turn_body(), &steer.payload)
            .map_err(|e| anyhow::anyhow!("append: {e:?}"))?,
    );
    let mut filtered_stored = None;
    let mut filter_applied = false;
    let mut manifest = ManifestBuilder::new("test".to_string());
    state.store.write().await.enqueue_reminder(&session, steer);

    let to_confirm = drain(
        &state,
        &session,
        &TurnOrigin::Primary,
        &mut InjectBookkeeping {
            post_filter_body: &mut body,
            filtered_stored: &mut filtered_stored,
            filter_applied: &mut filter_applied,
            request_id: RequestId::next(),
        },
        &mut manifest,
    )
    .await;

    assert_eq!(to_confirm.len(), 1);
    assert_eq!(reverted_row(&pool, intervention).await?, (false, None));
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}

async fn drained(state: &AppState, session: &str, body: &mut Bytes) -> Vec<SystemReminder> {
    drain(
        state,
        session,
        &TurnOrigin::Primary,
        &mut InjectBookkeeping {
            post_filter_body: body,
            filtered_stored: &mut None,
            filter_applied: &mut false,
            request_id: RequestId::next(),
        },
        &mut ManifestBuilder::new("test".to_string()),
    )
    .await
}

#[tokio::test]
async fn drain_steer_on_a_refused_message_sent_along_with_a_new_one_is_not_added_again()
-> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let steer = steerer_reminder(uuid::Uuid::new_v4());
    let said = |text: &str| serde_json::json!({"type": "text", "text": text});
    let mut body = Bytes::from(serde_json::to_vec(&serde_json::json!({"messages": [
        {"role": "user", "content": [said("refused"), said(&steer.payload)]},
        {"role": "user", "content": [said("next")]},
    ]}))?);
    let before = body.clone();
    state.store.write().await.enqueue_reminder(&session, steer);

    let to_confirm = drained(&state, &session, &mut body).await;

    assert_eq!(body, before);
    assert_eq!(to_confirm.len(), 1);
    Ok(())
}

#[tokio::test]
async fn drain_once_per_session_reminder_of_a_refused_request_goes_out_with_the_next_prompt()
-> anyhow::Result<()> {
    let session = uuid::Uuid::new_v4().to_string();
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let warning = SystemReminder {
        source: ReminderSource::Diagnostic,
        payload: "<system-reminder source=\"proxy-diagnostic\">\nwrong id\n</system-reminder>"
            .to_string(),
    };
    state
        .store
        .write()
        .await
        .enqueue_reminder(&session, warning);
    let mut refused = user_turn_body();
    let carried = drained(&state, &session, &mut refused).await;
    assert_eq!(carried.len(), 1);

    CarriedReminders::new(&state, &session, carried, None)
        .not_delivered(reqwest::StatusCode::from_u16(529)?)
        .await;

    let mut next = user_turn_body();
    let carried = drained(&state, &session, &mut next).await;
    assert_eq!(carried.len(), 1);
    assert!(String::from_utf8_lossy(&next).contains("wrong id"));
    Ok(())
}
