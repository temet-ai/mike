use crate::first_request_placement::registered;

use mike::state::AppState;
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::MockServer;

use super::support::{body_with_working_dir, insert_lesson, send_request};

const LESSON: &str = "keep the harbour lights table sorted by name";
const EARLIER_PROMPT: &str = "sort the harbour lights table";

pub(super) struct Located<'a> {
    pub state: &'a AppState,
    pub pool: &'a PgPool,
    pub proxy_url: &'a str,
    pub project: i64,
    pub root: &'a str,
}

fn continued(root: &str, prompt: &str) -> Value {
    let mut body = body_with_working_dir(root, prompt);
    body["thread"] = json!({"type": "continue", "previous_message_id": "msg_lesson"});
    body
}

async fn last_forwarded(mock: &MockServer) -> anyhow::Result<String> {
    let received = mock.received_requests().await.unwrap_or_default();
    let last = received
        .last()
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    Ok(serde_json::from_slice::<Value>(&last.body)?["messages"].to_string())
}

pub(super) async fn new_prompt_alone_is_matched_with_the_earlier_one(
    at: Located<'_>,
    client: &reqwest::Client,
    mock: &MockServer,
) -> anyhow::Result<()> {
    let session = registered(at.state, at.root, at.project).await?;
    let first = body_with_working_dir(at.root, EARLIER_PROMPT);
    send_request(client, at.proxy_url, &session, &first).await?;
    insert_lesson(at.pool, at.project, "correction", LESSON, "daily").await?;
    mike::lesson_worker::refresh_lesson_cache(at.state).await;

    let next = continued(at.root, "yes, please do");
    send_request(client, at.proxy_url, &session, &next).await?;

    let sent = last_forwarded(mock).await?;
    assert!(!sent.contains(EARLIER_PROMPT), "{sent}");
    assert!(sent.contains(LESSON), "{sent}");
    Ok(())
}
