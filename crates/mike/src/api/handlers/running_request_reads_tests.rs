use axum::extract::{Path, Query, State};
use axum::http::StatusCode;

use super::*;
use crate::store::persistence::test_support::TestDb;

const RUNNING: u64 = 752_900_001;

async fn with_a_running_request() -> anyhow::Result<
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
    running.status = RequestStatus::Pending;
    persist.hold_request_row(running.id);
    state.store.write().await.insert(running);
    state.persist = Some(persist);
    Ok(Some((state, db)))
}

#[tokio::test]
async fn response_body_of_a_running_request_says_pending_not_unknown() -> anyhow::Result<()> {
    let Some((state, db)) = with_a_running_request().await? else {
        return Ok(());
    };
    let response = get_response_body(
        State(state),
        Path(RUNNING),
        Query(BodyPointerParams::default()),
    )
    .await;
    let body = axum::body::to_bytes(response.into_body(), 4096).await?;
    let answer: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|e| anyhow::anyhow!("an empty 404 reads as an unknown request: {e}"))?;
    assert_eq!(answer["status"], "Pending");
    db.cleanup().await
}

#[tokio::test]
async fn summary_of_a_running_request_is_answered() -> anyhow::Result<()> {
    let Some((state, db)) = with_a_running_request().await? else {
        return Ok(());
    };
    let answer = get_request_summary(State(state), Path(RUNNING)).await;
    assert_eq!(answer.err(), None::<StatusCode>);
    db.cleanup().await
}
