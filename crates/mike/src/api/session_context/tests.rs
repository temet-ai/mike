use std::time::Duration;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use uuid::Uuid;

use super::{CARD_BUDGET, ContextRequest, MOST_FOR_A_CARD, card_budget, post_session_context};
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::test_support::{acquire_ephemeral_db, starve_pool};

fn request() -> Json<ContextRequest> {
    Json(ContextRequest {
        project: "/tmp/session-context-test".to_owned(),
        serves: Vec::new(),
        prompt: None,
        cwd: None,
        earlier: Vec::new(),
    })
}

#[test]
fn a_card_takes_the_time_its_client_waits_and_little_when_the_client_does_not_say() {
    let waits = |more_ms: i64| {
        let by = chrono::Utc::now().timestamp_millis() + more_ms;
        let mut headers = HeaderMap::new();
        headers.extend(HeaderValue::from_str(&by.to_string()).map(|by| {
            (
                axum::http::HeaderName::from_static("x-mike-deadline-ms"),
                by,
            )
        }));
        card_budget(&headers)
    };
    assert_eq!(card_budget(&HeaderMap::new()), CARD_BUDGET);
    assert_eq!(waits(3_600_000), MOST_FOR_A_CARD);
    assert_eq!(waits(-1), Duration::ZERO);
}

#[tokio::test]
async fn context_non_uuid_session_is_400() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    crate::state::serve_every_stage_for_tests(&state);
    let answer = post_session_context(
        State(state),
        Path("not-a-uuid".to_owned()),
        HeaderMap::new(),
        request(),
    )
    .await;
    assert_eq!(answer.err(), Some(StatusCode::BAD_REQUEST));
    Ok(())
}

#[tokio::test]
async fn context_answers_the_identity_block_tagged_with_its_stage() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    crate::state::serve_every_stage_for_tests(&state);
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.self_identity_reminder = true;
    state.in_force.set_toggles(toggles);
    let id = Uuid::new_v4().to_string();
    let Ok(Json(answer)) = post_session_context(
        State(state.clone()),
        Path(id.clone()),
        HeaderMap::new(),
        request(),
    )
    .await
    else {
        anyhow::bail!("a UUID session must be answered");
    };
    let [block] = answer.blocks.as_slice() else {
        anyhow::bail!("expected one block: {answer:?}");
    };
    assert_eq!(block.stage, "self_identity");
    assert!(block.text.contains(&id));
    assert!(crate::client_stages::left_to_client(
        &state,
        &id,
        crate::client_stages::SELF_IDENTITY
    ));
    Ok(())
}

#[tokio::test]
async fn context_while_the_pool_is_stalled_answers_before_the_stall_ends() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    crate::state::serve_every_stage_for_tests(&state);
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.self_identity_reminder = true;
    toggles.workspace_briefing = true;
    toggles.change_record_tail = true;
    toggles.reminders = true;
    state.in_force.set_toggles(toggles);
    state.persist = Some(handle.clone());
    let id = Uuid::new_v4().to_string();
    let stall = starve_pool(handle.pool(), Duration::from_secs(3)).await?;
    let answer = post_session_context(
        State(state.clone()),
        Path(id.clone()),
        HeaderMap::new(),
        request(),
    )
    .await;
    stall.abort();
    assert!(stall.await.is_err_and(|stopped| stopped.is_cancelled()));
    assert!(answer.is_ok());
    for stage in [
        crate::client_stages::CHANGE_RECORD_TAIL,
        crate::client_stages::WORKSPACE_BRIEFING,
    ] {
        assert!(
            crate::client_stages::left_to_client(&state, &id, stage),
            "{stage} is declared before the gather, so a stalled pool cannot leave the proxy unaware"
        );
    }
    state.shutdown().cancel();
    db.cleanup().await
}
