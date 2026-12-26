use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use bytes::Bytes;
use http::Response;
use http_body_util::{BodyExt, Full};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;

use crate::common::*;
use crate::harness::{
    INTERCEPT_HOST, RunningProxy, closed_health_url, spawn_forward, wait_until_probed,
    write_extra_ca,
};

const PROBE_INTERVAL: Duration = Duration::from_millis(10);
const NEVER_PROBED: Duration = Duration::from_secs(60);

struct Lane {
    sidecar: RunningProxy,
    openai: StubHandle,
    _ca_dir: TempDir,
}

async fn lane(upstream: String, health: Option<&StubHandle>) -> Result<Lane> {
    let (openai, ca_pem) = tls_http_stub(INTERCEPT_HOST, "direct-ok").await?;
    let (ca_dir, extra_ca) = write_extra_ca(&ca_pem)?;
    let sidecar = spawn_forward(
        upstream,
        health.map_or_else(closed_health_url, |stub| {
            format!("http://{}/api/health", stub.addr)
        }),
        Some(extra_ca),
        Some(openai.addr.to_string()),
        health.map_or(NEVER_PROBED, |_| PROBE_INTERVAL),
    )
    .await?;
    if let Some(stub) = health {
        wait_until_probed(stub).await?;
    }
    Ok(Lane {
        sidecar,
        openai,
        _ca_dir: ca_dir,
    })
}

async fn lane_to(mike: &StubHandle) -> Result<Lane> {
    let health = plain_http_stub("{\"status\":\"ok\"}").await?;
    lane(format!("http://{}", mike.addr), Some(&health)).await
}

async fn lane_without_mike() -> Result<Lane> {
    lane("http://127.0.0.1:1".to_string(), None).await
}

fn turn<'a>(path: &'a str, headers: &'a [(&'a str, &'a str)]) -> CodexRequest<'a> {
    CodexRequest {
        method: "POST",
        path,
        headers,
        body: b"{\"model\":\"m\"}",
    }
}

fn get(path: &str) -> CodexRequest<'_> {
    CodexRequest {
        method: "GET",
        path,
        headers: &[],
        body: b"",
    }
}

#[tokio::test]
async fn codex_request_reaches_mike_with_the_pid_of_the_process_that_sent_it() -> Result<()> {
    let mike = plain_http_stub("routed-ok").await?;
    let lane = lane_to(&mike).await?;
    let mut codex = CodexClient::connect(lane.sidecar.addr).await?;

    let first = codex
        .text(turn("/codex/responses", &[("x-mike-codex-home", "/h")]))
        .await?;
    let second = codex.text(turn("/codex/models", &[])).await?;
    let launched = codex.text(turn("/codex/launch/u/responses", &[])).await?;

    assert_eq!(first, (200, "routed-ok".to_string()));
    assert_eq!((second.0, launched.0), (200, 200));
    let received = mike.received.lock().await;
    let pid = std::process::id();
    assert_eq!(
        received.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
        [
            format!("/codex/pid/{pid}/responses").as_str(),
            format!("/codex/pid/{pid}/models").as_str(),
            "/codex/launch/u/responses",
        ]
    );
    assert_eq!(received[0].body, b"{\"model\":\"m\"}");
    assert!(received[0].has_header("x-mike-codex-home", "/h"));
    assert!(lane.openai.received.lock().await.is_empty());
    Ok(())
}

#[tokio::test]
async fn codex_goes_straight_to_openai_while_mike_is_down() -> Result<()> {
    let lane = lane_without_mike().await?;
    let mut codex = CodexClient::connect(lane.sidecar.addr).await?;

    let login = [
        ("chatgpt-account-id", "a"),
        ("authorization", "Bearer t"),
        ("x-mike-codex-home", "/h"),
        SESSION_ORIGIN,
    ];
    let answered = codex.text(turn("/codex/pid/42/responses", &login)).await?;
    codex
        .text(turn("/codex/responses", &[("authorization", "Bearer sk")]))
        .await?;

    assert_eq!(answered, (200, "direct-ok".to_string()));
    let received = lane.openai.received.lock().await;
    let [login, key] = received.as_slice() else {
        return Err(anyhow!("expected two direct requests, got {received:?}"));
    };
    assert_eq!(login.path, "/backend-api/codex/responses");
    assert!(login.has_header("host", "chatgpt.com"));
    assert!(login.has_header("authorization", "Bearer t"));
    assert!(login.lacks_header("x-mike-codex-home"));
    assert!(login.lacks_header(SESSION_ORIGIN.0));
    assert_eq!(login.body, b"{\"model\":\"m\"}");
    assert_eq!(key.path, "/v1/responses");
    assert!(key.has_header("host", "api.openai.com"));
    Ok(())
}

fn capture_unavailable() -> Response<Full<Bytes>> {
    let mut answer = Response::new(Full::new(Bytes::from_static(b"Codex capture unavailable")));
    *answer.status_mut() = http::StatusCode::SERVICE_UNAVAILABLE;
    answer.headers_mut().insert(
        "x-mike-capture-unavailable",
        http::HeaderValue::from_static("1"),
    );
    answer
}

#[tokio::test]
async fn codex_goes_straight_to_openai_when_mike_cannot_capture_it() -> Result<()> {
    let mike = plain_reply_stub(capture_unavailable).await?;
    let lane = lane_to(&mike).await?;
    let mut codex = CodexClient::connect(lane.sidecar.addr).await?;

    let answered = codex.text(turn("/codex/responses", &[])).await?;

    assert_eq!(answered, (200, "direct-ok".to_string()));
    assert_eq!(mike.received.lock().await.len(), 1);
    assert_eq!(lane.openai.received.lock().await[0].path, "/v1/responses");
    Ok(())
}

#[tokio::test]
async fn codex_request_that_fails_after_mike_took_it_is_not_sent_twice() -> Result<()> {
    let mike = accept_then_reset_stub().await?;
    let health = plain_http_stub("{\"status\":\"ok\"}").await?;
    let lane = lane(format!("http://{mike}"), Some(&health)).await?;
    let mut codex = CodexClient::connect(lane.sidecar.addr).await?;

    let (status, _) = codex.text(turn("/codex/responses", &[])).await?;

    assert_eq!(status, 502);
    assert!(lane.openai.received.lock().await.is_empty());
    Ok(())
}

#[tokio::test]
async fn sidecar_answers_route_health_and_refuses_websockets_itself() -> Result<()> {
    let mike = plain_http_stub("routed-ok").await?;
    let up = lane_to(&mike).await?;
    let mut codex = CodexClient::connect(up.sidecar.addr).await?;

    let (status, body) = codex.text(get("/codex/route-health")).await?;
    let (refused, _) = codex
        .text(CodexRequest {
            headers: &[("connection", "Upgrade"), ("upgrade", "websocket")],
            ..get("/codex/responses")
        })
        .await?;

    assert_eq!(status, 200);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body)?,
        serde_json::json!({"lane": "codex", "mike": "up"})
    );
    assert_eq!(refused, 426);
    assert!(mike.received.lock().await.is_empty());
    assert!(up.openai.received.lock().await.is_empty());

    let down = lane_without_mike().await?;
    let mut codex = CodexClient::connect(down.sidecar.addr).await?;
    let (_, body) = codex.text(get("/codex/route-health")).await?;
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body)?["mike"],
        "unknown"
    );
    Ok(())
}

#[tokio::test]
async fn codex_answer_streams_through_event_by_event() -> Result<()> {
    let gate = Arc::new(Semaphore::new(0));
    let paced = Arc::clone(&gate);
    let mike = paced_sse_stub(2, move || {
        let gate = Arc::clone(&paced);
        async move {
            if let Ok(permit) = gate.acquire().await {
                permit.forget();
            }
        }
    })
    .await?;
    let lane = lane_to(&mike).await?;
    let mut codex = CodexClient::connect(lane.sidecar.addr).await?;
    let mut answer = codex.send(turn("/codex/responses", &[])).await?;

    for event in 1..=2 {
        gate.add_permits(1);
        let frame = answer.body_mut().frame().await.context("an event")??;
        let data = frame.into_data().map_err(|_| anyhow!("trailers"))?;
        assert_eq!(data, sse_frame(event).as_bytes());
    }
    assert!(answer.body_mut().frame().await.is_none());
    Ok(())
}

#[tokio::test]
async fn plain_request_for_any_other_path_is_still_a_bad_request() -> Result<()> {
    let lane = lane_without_mike().await?;
    let mut stream = TcpStream::connect(lane.sidecar.addr).await?;
    stream
        .write_all(b"GET /codexes HTTP/1.1\r\nhost: x\r\n\r\n")
        .await?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await?;
    assert!(answer.starts_with("HTTP/1.1 400 "), "{answer}");
    Ok(())
}
