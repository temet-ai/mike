use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::relay_test_support::{Harness, bind_session, harness, next_recorded};
use super::routes;

pub(super) const TUI: &str = "codex-tui/0.179.0 (Arch Linux; x86_64) ghostty (codex-tui; 0.179.0)";
pub(super) const EXEC: &str =
    "codex_exec/0.179.0 (Arch Linux; x86_64) unknown (codex_exec; 0.179.0)";

pub(super) struct Codex {
    pub(super) harness: Harness,
    pub(super) upstream: MockServer,
    pub(super) session: Uuid,
    pub(super) agent: &'static str,
    pub(super) source: &'static str,
    pub(super) cwd: String,
    pub(super) history: Vec<Value>,
}

pub(super) fn message(role: &str, turn: &str, text: &str) -> Value {
    let kind = if role == "assistant" {
        "output_text"
    } else {
        "input_text"
    };
    json!({"type": "message", "id": format!("msg_{role}_{turn}"), "role": role, "content": [{"type": kind, "text": text}],
           "internal_chat_message_metadata_passthrough": {"turn_id": turn}})
}

fn stream(items: &[Value]) -> String {
    let done = items
        .iter()
        .map(|item| json!({"type": "response.output_item.done", "item": item}));
    let completed = json!({"type": "response.completed", "response": {
        "id": format!("resp_{}", Uuid::new_v4()), "status": "completed", "model": "gpt-6",
        "usage": {"input_tokens": 9, "output_tokens": 2, "total_tokens": 11}}});
    done.chain([completed])
        .map(|event| format!("data: {event}\n\n"))
        .collect()
}

impl Codex {
    pub(super) async fn start(agent: &'static str) -> anyhow::Result<Option<Self>> {
        let upstream = MockServer::start().await;
        let Some(harness) = harness(&upstream.uri(), "http://127.0.0.1:1").await? else {
            return Ok(None);
        };
        let session = Uuid::new_v4();
        bind_session(&harness, session).await?;
        Ok(Some(Self {
            harness,
            upstream,
            session,
            agent,
            source: "user",
            cwd: "/work/app".into(),
            history: vec![message(
                "user",
                "turn-0",
                "<environment_context>\n  <cwd>/work</cwd>\n</environment_context>",
            )],
        }))
    }

    pub(super) async fn send(
        &mut self,
        turn: &str,
        status: u16,
        answer: &[Value],
    ) -> anyhow::Result<()> {
        self.upstream.reset().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(stream(answer)),
            )
            .mount(&self.upstream)
            .await;
        let session = self.session.to_string();
        let metadata = json!({"session_id": session, "thread_id": session, "turn_id": turn,
            "request_kind": "turn", "thread_source": self.source,
            "workspaces": {(self.cwd.as_str()): {"has_changes": false}}});
        let body = json!({"model": "gpt-6", "input": self.history});
        let request = Request::post("/codex/responses")
            .header("user-agent", self.agent)
            .header("session-id", &session)
            .header("thread-id", &session)
            .header("x-codex-turn-metadata", metadata.to_string())
            .body(Body::from(serde_json::to_vec(&body)?))?;
        let response = routes(self.harness.state.clone()).oneshot(request).await?;
        response.into_body().collect().await?;
        next_recorded(&mut self.harness).await?;
        if status == 200 {
            self.history.extend_from_slice(answer);
        }
        Ok(())
    }

    pub(super) async fn asks(
        &mut self,
        turn: &str,
        prompt: &str,
        answer: &str,
    ) -> anyhow::Result<()> {
        self.history.push(message("user", turn, prompt));
        self.send(turn, 200, &[message("assistant", turn, answer)])
            .await
    }

    pub(super) async fn turns(&self) -> anyhow::Result<Vec<(String, String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT t.user_prompt, t.opened_by,
                    (SELECT count(*) FROM requests.requests r WHERE r.operator_turn_id = t.id)
               FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
              WHERE s.session_uuid = $1 ORDER BY t.id",
        )
        .bind(self.session)
        .fetch_all(self.harness.persist.pool())
        .await?)
    }

    pub(super) async fn session_row(
        &self,
    ) -> anyhow::Result<(String, Option<String>, Option<String>)> {
        Ok(sqlx::query_as(
            "SELECT kind, launcher, client FROM sessions.sessions WHERE session_uuid = $1",
        )
        .bind(self.session)
        .fetch_one(self.harness.persist.pool())
        .await?)
    }
}
