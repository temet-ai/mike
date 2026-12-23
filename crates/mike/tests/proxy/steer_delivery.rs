use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use mike::app::proxy_router;
use mike::config::ProxyConfig;
use mike::state::AppState;
use mike::store::models::{ReminderSource, SystemReminder};
use serde_json::json;
use tokio::net::TcpListener;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::anthropic_fixtures::MockResponse;
use crate::common::wait_for;

const STEER: &str = "stop and look again";

async fn start(upstream: &str) -> anyhow::Result<(String, AppState)> {
    start_with(upstream, &[]).await
}

async fn start_with(upstream: &str, options: &[&str]) -> anyhow::Result<(String, AppState)> {
    mike::feature_settings::install();
    let config = ProxyConfig::try_parse_from(
        [
            "mike",
            "--upstream-url",
            upstream,
            "--proxy-listen-addr",
            "127.0.0.1:0",
            "--inspect-listen-addr",
            "127.0.0.1:0",
            "--persist-enabled",
            "0",
        ]
        .iter()
        .chain(options),
    )?;
    let state = AppState::new(config).await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let app = proxy_router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    Ok((url, state))
}

async fn queue_steer(state: &AppState, session: &str) {
    let steer = SystemReminder {
        source: ReminderSource::Steerer {
            kind: "refocus".into(),
            intervention_uuid: uuid::Uuid::new_v4().to_string(),
            advisory: false,
        },
        payload: format!("<system-reminder source=\"proxy-steerer\">{STEER}</system-reminder>"),
    };
    state.store.write().await.enqueue_reminder(session, steer);
}

async fn send(proxy: &str, session: &str) -> reqwest::Result<u16> {
    let answer = reqwest::Client::new()
        .post(format!("{proxy}/v1/messages"))
        .header("x-api-key", "sk-test-key")
        .header("anthropic-version", "2023-06-01")
        .header("x-claude-code-session-id", session)
        .json(&json!({
            "model": "claude-sonnet-4-20250514",
            "max_tokens": 100,
            "thread": {"type": "continue", "previous_message_id": "msg_1"},
            "messages": [{"role": "user", "content": [{"type": "text", "text": "go on"}]}]
        }))
        .send()
        .await?;
    let status = answer.status().as_u16();
    answer.bytes().await?;
    Ok(status)
}

async fn is_queued_again(state: &AppState, session: &str) -> bool {
    wait_for(Duration::from_secs(5), || async {
        state.store.read().await.peek_reminders(session).len() == 1
    })
    .await
}

async fn steers_per_request(server: &MockServer) -> Vec<usize> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| {
            String::from_utf8_lossy(&request.body)
                .matches(STEER)
                .count()
        })
        .collect()
}

fn overloaded_then_ok(refusals: usize) -> impl Fn(&Request) -> ResponseTemplate {
    let seen = AtomicUsize::new(0);
    move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) < refusals {
            ResponseTemplate::new(529).set_body_json(json!({
                "type": "error",
                "error": {"type": "overloaded_error", "message": "Overloaded"}
            }))
        } else {
            ResponseTemplate::new(200)
                .set_body_json(MockResponse::new("msg_2").text("Done.").usage(1, 1).build())
        }
    }
}

#[tokio::test]
async fn steer_request_retried_after_overload_carries_it_once_each_time() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(overloaded_then_ok(3))
        .mount(&server)
        .await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = uuid::Uuid::new_v4().to_string();
    queue_steer(&state, &session).await;

    let mut statuses = Vec::new();
    for _ in 0..4 {
        statuses.push(send(&proxy, &session).await?);
    }

    assert_eq!(statuses, vec![529, 529, 529, 200]);
    assert_eq!(steers_per_request(&server).await, vec![1, 1, 1, 1]);
    assert!(state.store.read().await.peek_reminders(&session).is_empty());
    Ok(())
}

#[tokio::test]
async fn steer_upstream_unreachable_is_queued_again() -> anyhow::Result<()> {
    let closed = TcpListener::bind("127.0.0.1:0").await?.local_addr()?;
    let (proxy, state) = start(&format!("http://{closed}")).await?;
    let session = uuid::Uuid::new_v4().to_string();
    queue_steer(&state, &session).await;

    assert_eq!(send(&proxy, &session).await?, 502);

    assert!(is_queued_again(&state, &session).await);
    Ok(())
}

#[tokio::test]
async fn steer_client_leaves_before_the_answer_is_queued_again() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(60)))
        .mount(&server)
        .await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = uuid::Uuid::new_v4().to_string();
    queue_steer(&state, &session).await;

    let client = tokio::spawn({
        let session = session.clone();
        async move { send(&proxy, &session).await }
    });
    let reached = wait_for(Duration::from_secs(5), || async {
        !steers_per_request(&server).await.is_empty()
    })
    .await;
    client.abort();

    assert!(reached);
    assert_eq!(steers_per_request(&server).await, vec![1]);
    assert!(is_queued_again(&state, &session).await);
    Ok(())
}

#[tokio::test]
async fn steer_refused_for_capacity_is_queued_again() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    let (proxy, state) = start_with(&server.uri(), &["--max-in-flight", "1"]).await?;
    let _held = mike::state::register_in_flight_for_tests(&state, "synthetic".into());
    let session = uuid::Uuid::new_v4().to_string();
    queue_steer(&state, &session).await;

    assert_eq!(send(&proxy, &session).await?, 503);

    assert!(is_queued_again(&state, &session).await);
    Ok(())
}
