use axum::extract::{Path, Query, State};
use axum::http::StatusCode;

use super::*;
use crate::store::persistence::test_support::TestDb;

const RUNNING: u64 = 752_900_001;

async fn with_a_held_request(
    status: RequestStatus,
    response_body: Option<Bytes>,
) -> anyhow::Result<
    Option<(
        AppState,
        crate::store::persistence::test_support::TestDbHandle,
    )>,
> {
    let Some(bootstrap) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let db = bootstrap.acquire().await?;
    let persist = db.persist().await?;
    let mut state = AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let mut running = tests_01::sample_request();
    running.id = RequestId::from_raw(RUNNING);
    running.status = status;
    running.response_body = response_body;
    persist.hold_request_row(running.id);
    state.store.write().await.insert(running);
    state.persist = Some(persist);
    Ok(Some((state, db)))
}

async fn assert_response_body_is_pending(
    status: RequestStatus,
    held: Option<Bytes>,
) -> anyhow::Result<()> {
    let Some((state, db)) = with_a_held_request(status, held).await? else {
        return Ok(());
    };
    let response = get_response_body(
        State(state),
        Path(RUNNING),
        Query(BodyPointerParams::default()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = axum::body::to_bytes(response.into_body(), 4096).await?;
    let answer: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| anyhow::anyhow!("an empty 404 reads as an unknown request: {e}"))?;
    assert_eq!(answer["status"], "Pending");
    db.cleanup().await
}

#[tokio::test]
async fn response_body_of_a_running_request_says_pending_not_unknown() -> anyhow::Result<()> {
    assert_response_body_is_pending(RequestStatus::Pending, None).await
}

#[tokio::test]
async fn response_body_that_is_still_arriving_says_pending_not_a_part_of_it() -> anyhow::Result<()>
{
    let part = Bytes::from_static(b"{\"text\":\"hal");
    assert_response_body_is_pending(RequestStatus::Streaming, Some(part)).await
}

#[tokio::test]
async fn summary_of_a_running_request_is_answered() -> anyhow::Result<()> {
    let Some((state, db)) = with_a_held_request(RequestStatus::Pending, None).await? else {
        return Ok(());
    };
    let answer = get_request_summary(State(state), Path(RUNNING)).await;
    assert_eq!(answer.err(), None::<StatusCode>);
    db.cleanup().await
}

#[test]
fn a_running_subagent_request_has_no_known_lane_to_look_for_a_predecessor() {
    let mut running = tests_01::sample_request();
    running.turn_origin = "subagent".to_owned();
    running.agent_instance_id = None;
    assert!(!super::request_summary::has_known_lane(&running));
    running.agent_instance_id = Some(7);
    assert!(super::request_summary::has_known_lane(&running));
    running.turn_origin = "primary".to_owned();
    running.agent_instance_id = None;
    assert!(super::request_summary::has_known_lane(&running));
}
