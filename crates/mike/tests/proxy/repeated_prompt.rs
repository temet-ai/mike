use std::time::Duration;

use mike::app::proxy_router;
use mike::config::ProxyConfig;
use mike::state::AppState;
use mike::store::models::{ReminderSource, SystemReminder};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::anthropic_fixtures::MockResponse;
use crate::sse::sse_body;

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

async fn send(proxy: &str, session: &str, body: Value) -> anyhow::Result<()> {
    reqwest::Client::new()
        .post(format!("{proxy}/v1/messages"))
        .header("x-api-key", "sk-test-key")
        .header("anthropic-version", "2023-06-01")
        .header("x-claude-code-session-id", session)
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    Ok(())
}

async fn prompt(proxy: &str, session: &str, previous: &str, text: &str) -> anyhow::Result<()> {
    let body = json!({
        "model": "claude-sonnet-4-20250514",
        "max_tokens": 100,
        "thread": {"type": "continue", "previous_message_id": previous},
        "messages": [said("user", text)]
    });
    send(proxy, session, body).await
}

async fn converse(proxy: &str, session: &str, messages: &[Value]) -> anyhow::Result<()> {
    let body = json!({
        "model": "claude-sonnet-4-20250514",
        "max_tokens": 100,
        "messages": messages
    });
    send(proxy, session, body).await
}

fn said(role: &str, text: &str) -> Value {
    json!({"role": role, "content": [{"type": "text", "text": text}]})
}

async fn answering_done(server: &MockServer) {
    let done = MockResponse::new("msg_reply").text("Done.").usage(1, 1);
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(200).set_body_json(done.build()))
        .mount(server)
        .await;
}

async fn steered_messages(server: &MockServer) -> Vec<Vec<usize>> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| {
            let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            body["messages"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .filter(|(_, message)| message.to_string().contains(STEER))
                .map(|(index, _)| index)
                .collect()
        })
        .collect()
}

async fn steered_session(state: &AppState) -> String {
    let session = uuid::Uuid::new_v4().to_string();
    let mut store = state.store.write().await;
    store.enqueue_reminder(&session, steer());
    session
}

#[tokio::test]
async fn steer_same_words_typed_again_later_is_not_repeated() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    answering_done(&server).await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = steered_session(&state).await;

    prompt(&proxy, &session, "msg_1", "continue").await?;
    prompt(&proxy, &session, "msg_2", "and the tests").await?;
    prompt(&proxy, &session, "msg_3", "continue").await?;

    assert_eq!(
        steered_messages(&server).await,
        vec![vec![0], vec![], vec![]]
    );
    Ok(())
}

#[tokio::test]
async fn steer_answered_stays_on_its_message_in_the_whole_conversation() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    answering_done(&server).await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = steered_session(&state).await;

    prompt(&proxy, &session, "msg_1", "check").await?;
    let messages = [
        said("user", "start"),
        said("assistant", "Done."),
        said("user", "check"),
        said("assistant", "Done."),
        said("user", "check"),
    ];
    converse(&proxy, &session, &messages).await?;

    assert_eq!(steered_messages(&server).await, vec![vec![0], vec![2]]);
    Ok(())
}

fn streamed(id: &str, ending: &[(&str, &str)]) -> ResponseTemplate {
    let start = json!({"type": "message_start", "message": {
        "id": id, "type": "message", "role": "assistant", "content": [], "model": "m",
        "stop_reason": null, "usage": {"input_tokens": 1, "output_tokens": 0}
    }})
    .to_string();
    let events = [&[("message_start", start.as_str())], ending].concat();
    ResponseTemplate::new(200).set_body_raw(sse_body(&events), "text/event-stream")
}

fn broken_off() -> ResponseTemplate {
    let overloaded =
        r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
    streamed("msg_broken", &[("error", overloaded)])
}

fn completed() -> ResponseTemplate {
    let end = r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}}"#;
    let ending = [
        ("message_delta", end),
        ("message_stop", r#"{"type":"message_stop"}"#),
    ];
    streamed("msg_done", &ending)
}

async fn reply_is_kept(state: &AppState, id: &str) -> anyhow::Result<()> {
    let next = json!({"thread": {"type": "continue", "previous_message_id": id}}).to_string();
    let kept = async {
        while !state
            .store
            .read()
            .await
            .continued_reply(next.as_bytes())
            .is_known()
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    Ok(tokio::time::timeout(Duration::from_secs(5), kept).await?)
}

#[tokio::test]
async fn steer_whose_answer_broke_off_is_carried_by_the_whole_resend() -> anyhow::Result<()> {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(broken_off())
        .mount(&server)
        .await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = steered_session(&state).await;

    prompt(&proxy, &session, "msg_1", "check").await?;
    let messages = [
        said("user", "start"),
        said("assistant", "one"),
        said("user", "check"),
    ];
    converse(&proxy, &session, &messages).await?;

    assert_eq!(steered_messages(&server).await, vec![vec![0], vec![2]]);
    Ok(())
}

#[tokio::test]
async fn steer_answered_on_its_second_try_leaves_the_next_equal_prompt_bare() -> anyhow::Result<()>
{
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(broken_off())
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(completed())
        .mount(&server)
        .await;
    let (proxy, state) = start(&server.uri()).await?;
    let session = steered_session(&state).await;

    prompt(&proxy, &session, "msg_1", "check").await?;
    prompt(&proxy, &session, "msg_1", "check").await?;
    reply_is_kept(&state, "msg_done").await?;
    let messages = [
        said("user", "start"),
        said("assistant", "Done."),
        said("user", "check"),
        said("assistant", "Done."),
        said("user", "check"),
    ];
    converse(&proxy, &session, &messages).await?;

    assert_eq!(
        steered_messages(&server).await,
        vec![vec![0], vec![0], vec![2]]
    );
    Ok(())
}
