use crate::first_request_placement::registered;

use std::time::Duration;

use mike::state::AppState;
use mike::store::RequestStore;
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::MockServer;

use super::support::{body_with_working_dir, insert_lesson, send_request};

const LESSON: &str = "keep the harbour lights table sorted by name";
const EARLIER_PROMPT: &str = "sort the harbour lights table";
const NEW_PROMPT: &str = "yes, please do";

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

async fn wait_for_written_prompts(pool: &PgPool, session: &str, count: i64) -> anyhow::Result<()> {
    let written = async {
        loop {
            let rows: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM requests.requests r
                   JOIN sessions.sessions s ON s.id = r.session_id
                  WHERE s.session_uuid = $1::uuid AND r.human_prompt <> ''",
            )
            .bind(session)
            .fetch_one(pool)
            .await?;
            if rows >= count {
                return anyhow::Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), written).await?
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

    let next = continued(at.root, NEW_PROMPT);
    send_request(client, at.proxy_url, &session, &next).await?;

    let sent = last_forwarded(mock).await?;
    assert!(!sent.contains(EARLIER_PROMPT), "{sent}");
    assert!(sent.contains(LESSON), "{sent}");

    wait_for_written_prompts(at.pool, &session, 2).await?;
    at.state.store.write().await.shed_to_target(0);
    let read_again = async {
        while RequestStore::earlier_prompts(&at.state.store, &session, 3).await
            != [NEW_PROMPT, EARLIER_PROMPT]
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), read_again).await?;
    Ok(())
}
