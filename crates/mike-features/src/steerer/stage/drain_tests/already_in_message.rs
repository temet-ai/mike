use bytes::Bytes;

use crate::config::ProxyConfig;
use crate::extract::request::TurnOrigin;
use crate::reminders::appender::append_block_to_last_user_message;
use crate::reminders::inject::InjectBookkeeping;
use crate::state::AppState;
use crate::steerer::stage::drain;
use crate::store::models::RequestId;
use crate::wire::manifest::{ManifestBuilder, StageOutcome};

use super::support::{steerer_reminder, user_turn_body};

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
