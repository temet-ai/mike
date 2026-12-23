use mike::app::proxy_router;
use mike::config::ProxyConfig;
use mike::state::AppState;
use mike::store::models::{ReminderSource, SystemReminder};
use serde_json::json;
use tokio::net::TcpListener;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::anthropic_fixtures::MockResponse;

const STEER: &str = "stop and look again";

async fn start(upstream: &str) -> anyhow::Result<(String, AppState)> {
    mike::feature_settings::install();
    let config = ProxyConfig::try_parse_from([
        "mike",
        "--upstream-url",
        upstream,
        "--proxy-listen-addr",
        "127.0.0.1:0",
        "--inspect-listen-addr",
        "127.0.0.1:0",
        "--persist-enabled",
        "0",
    ])?;
    let state = AppState::new(config).await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let app = proxy_router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    Ok((url, state))
}

fn steer() -> SystemReminder {
    SystemReminder {
        source: ReminderSource::Steerer {
            kind: "refocus".into(),
            intervention_uuid: uuid::Uuid::new_v4().to_string(),
            advisory: false,
        },
        payload: format!("<system-reminder source=\"proxy-steerer\">{STEER}</system-reminder>"),
    }
}

async fn prompt(proxy: &str, session: &str, previous: &str, text: &str) -> anyhow::Result<()> {
    reqwest::Client::new()
        .post(format!("{proxy}/v1/messages"))
        .header("x-api-key", "sk-test-key")
        .header("anthropic-version", "2023-06-01")
        .header("x-claude-code-session-id", session)
        .json(&json!({
            "model": "claude-sonnet-4-20250514",
            "max_tokens": 100,
            "thread": {"type": "continue", "previous_message_id": previous},
            "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
        }))
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    Ok(())
}

#[tokio::test]
async fn steer_same_words_typed_again_later_is_not_repeated() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                MockResponse::new("msg_reply")
                    .text("Done.")
                    .usage(1, 1)
                    .build(),
            ),
        )
        .mount(&server)
        .await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = uuid::Uuid::new_v4().to_string();
    state
        .store
        .write()
        .await
        .enqueue_reminder(&session, steer());

    prompt(&proxy, &session, "msg_1", "continue").await?;
    prompt(&proxy, &session, "msg_2", "and the tests").await?;
    prompt(&proxy, &session, "msg_3", "continue").await?;

    let steers: Vec<usize> = server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| {
            String::from_utf8_lossy(&request.body)
                .matches(STEER)
                .count()
        })
        .collect();
    assert_eq!(steers, vec![1, 0, 0]);
    Ok(())
}
