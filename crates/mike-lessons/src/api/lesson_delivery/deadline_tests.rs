use axum::body::{Body, Bytes, to_bytes};
use futures::stream;
use serde_json::{Value, json};

use super::*;
use crate::config::ProxyConfig;

#[test]
fn prompt_budget_reserves_transport_and_clamps_to_server_limit() {
    assert_eq!(budget(None, 0), SERVER_CAP);
    assert_eq!(budget(Some(i64::MAX), 0), SERVER_CAP);
    assert_eq!(budget(Some(300), 100), Duration::from_millis(150));
    assert_eq!(budget(Some(150), 100), Duration::ZERO);
    assert_eq!(budget(Some(i64::MIN), 100), Duration::ZERO);
}

#[test]
fn model_that_is_not_text_is_left_out_and_the_request_still_reads() -> anyhow::Result<()> {
    for (sent, told) in [
        (json!("claude-opus-5-6"), Some("claude-opus-5-6")),
        (json!({"id": "claude-opus-5-6"}), None),
        (Value::Null, None),
    ] {
        let body = json!({"session": "s", "project": "p", "prompt": "x", "model": sent});
        let request: ForPromptRequest = serde_json::from_value(body)?;
        assert_eq!(request.model.as_str(), told);
    }
    let without = json!({"session": "s", "project": "p", "prompt": "x"});
    let request: ForPromptRequest = serde_json::from_value(without)?;
    assert_eq!(request.model.as_str(), None);
    Ok(())
}

fn post(body: Body) -> Result<Request, axum::http::Error> {
    Request::post("/api/lessons/for-prompt")
        .header("content-type", "application/json")
        .body(body)
}

async fn skipped(response: Response, why: &str) -> anyhow::Result<()> {
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-mike-outcome"], why);
    let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), 2048).await?)?;
    assert_eq!(body["lessons"], json!([]));
    assert_eq!(body["memory_topics"], json!([]));
    for key in [
        "topic_catalog",
        "memory_grammar",
        "memory_keeper",
        "memory_keeper_hash",
    ] {
        assert_eq!(body.get(key), Some(&Value::Null));
    }
    Ok(())
}

#[tokio::test]
async fn admission_full_or_deadline_expired_skips_before_parsing() -> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    let admission = Semaphore::new(0);
    let busy = serve(&state, post(Body::empty())?, &admission).await;
    skipped(busy, "busy").await?;
    admission.add_permits(1);
    let mut req = post(Body::empty())?;
    req.headers_mut()
        .insert("x-mike-deadline-ms", HeaderValue::from_static("1"));
    skipped(serve(&state, req, &admission).await, "deadline").await?;
    let invalid = post(Body::from(
        r#"{"session":"bad","project":"p","prompt":"x"}"#,
    ))?;
    assert_eq!(
        serve(&state, invalid, &admission).await.status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(admission.available_permits(), 1);
    Ok(())
}

#[tokio::test]
async fn prompt_that_stalls_during_decode_keeps_one_deadline_and_releases_its_slot()
-> anyhow::Result<()> {
    let state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    tokio::time::pause();
    let admission = Semaphore::new(1);
    let body = Body::from_stream(stream::pending::<Result<Bytes, std::io::Error>>());
    let mut answer = std::pin::pin!(serve(&state, post(body)?, &admission));
    assert!(futures::poll!(&mut answer).is_pending());
    assert_eq!(admission.available_permits(), 0);
    tokio::time::advance(SERVER_CAP - Duration::from_millis(1)).await;
    assert!(futures::poll!(&mut answer).is_pending());
    tokio::time::advance(Duration::from_millis(1)).await;
    skipped(answer.await, "deadline").await?;
    assert_eq!(admission.available_permits(), 1);
    Ok(())
}
