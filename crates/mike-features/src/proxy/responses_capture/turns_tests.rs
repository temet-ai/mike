use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::proxy::responses_capture::relay_test_support::{
    Harness, bind_session, harness, next_recorded,
};
use crate::proxy::responses_capture::routes;

const TUI: &str = "codex-tui/0.179.0 (Arch Linux; x86_64) ghostty (codex-tui; 0.179.0)";
const EXEC: &str = "codex_exec/0.179.0 (Arch Linux; x86_64) unknown (codex_exec; 0.179.0)";

struct Codex {
    harness: Harness,
    upstream: MockServer,
    session: Uuid,
    agent: &'static str,
    source: &'static str,
    cwd: String,
    history: Vec<Value>,
}

fn message(role: &str, turn: &str, text: &str) -> Value {
    let kind = if role == "assistant" {
        "output_text"
    } else {
        "input_text"
    };
    json!({"type": "message", "role": role, "content": [{"type": kind, "text": text}],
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
    async fn start(agent: &'static str) -> anyhow::Result<Option<Self>> {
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
                "turn-1",
                "<environment_context>\n  <cwd>/work</cwd>\n</environment_context>",
            )],
        }))
    }

    async fn send(&mut self, turn: &str, status: u16, answer: &[Value]) -> anyhow::Result<()> {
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

    async fn asks(&mut self, turn: &str, prompt: &str, answer: &str) -> anyhow::Result<()> {
        self.history.push(message("user", turn, prompt));
        self.send(turn, 200, &[message("assistant", turn, answer)])
            .await
    }

    async fn turns(&self) -> anyhow::Result<Vec<(String, String, i64)>> {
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

    async fn session_row(&self) -> anyhow::Result<(String, Option<String>, Option<String>)> {
        Ok(sqlx::query_as(
            "SELECT kind, launcher, client FROM sessions.sessions WHERE session_uuid = $1",
        )
        .bind(self.session)
        .fetch_one(self.harness.persist.pool())
        .await?)
    }
}

fn turn(prompt: &str, opened_by: &str, requests: i64) -> (String, String, i64) {
    (prompt.into(), opened_by.into(), requests)
}

#[tokio::test]
async fn a_typed_prompt_opens_a_turn_that_holds_its_tools_and_answer() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex
        .history
        .push(message("user", "turn-1", "what is in this folder?"));
    let call = format!("call_{}", Uuid::new_v4());
    codex
        .send(
            "turn-1",
            200,
            &[json!({"type": "custom_tool_call", "call_id": call, "name": "exec", "input": "ls"})],
        )
        .await?;
    codex
        .history
        .push(json!({"type": "custom_tool_call_output", "call_id": call,
        "output": [{"type": "input_text", "text": "a.txt"}]}));
    codex
        .send(
            "turn-1",
            200,
            &[message("assistant", "turn-1", "One file.")],
        )
        .await?;
    codex.asks("turn-2", "thanks", "Welcome.").await?;

    assert_eq!(
        codex.turns().await?,
        [
            turn("what is in this folder?", "operator", 2),
            turn("thanks", "operator", 1)
        ]
    );
    let closed: (Option<String>, i64, Vec<String>) = sqlx::query_as(
        "SELECT t.final_assistant_text, t.tool_call_count, t.tools_used
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
          WHERE s.session_uuid = $1 AND t.closed_at IS NOT NULL",
    )
    .bind(codex.session)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(closed, (Some("One file.".into()), 1, vec!["exec".into()]));
    let output: Value = sqlx::query_scalar(
        "SELECT res.content FROM tools.results res JOIN tools.uses u ON u.id = res.tool_use_id
          WHERE u.wire_tool_use_id = $1",
    )
    .bind(&call)
    .fetch_one(codex.harness.persist.pool())
    .await?;
    assert_eq!(output, json!([{"type": "text", "text": "a.txt"}]));
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT k.code FROM prompt_kinds.classifications c
           JOIN prompt_kinds.kinds k ON k.id = c.kind_id
           JOIN sessions.sessions s ON s.id = c.session_id WHERE s.session_uuid = $1",
    )
    .bind(codex.session)
    .fetch_all(codex.harness.persist.pool())
    .await?;
    assert_eq!(kinds, ["operator", "operator"]);
    assert_eq!(
        codex.session_row().await?,
        (
            "interactive".into(),
            Some("person".into()),
            Some("codex".into())
        )
    );
    Ok(())
}

#[tokio::test]
async fn a_prompt_sent_again_after_a_failed_answer_opens_one_turn() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex.history.push(message("user", "turn-1", "hello"));
    codex.send("turn-1", 503, &[]).await?;
    codex
        .send("turn-1", 200, &[message("assistant", "turn-1", "Hi.")])
        .await?;
    assert_eq!(codex.turns().await?, [turn("hello", "operator", 2)]);
    codex.asks("turn-2", "hello", "Hi again.").await?;
    assert_eq!(codex.turns().await?.len(), 2);
    Ok(())
}

#[tokio::test]
async fn codex_exec_is_recorded_as_a_programs_session() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(EXEC).await? else {
        return Ok(());
    };
    codex.asks("turn-1", "do one round", "Done.").await?;
    assert_eq!(codex.turns().await?, [turn("do one round", "launcher", 1)]);
    assert_eq!(
        codex.session_row().await?,
        (
            "print".into(),
            Some("other_program".into()),
            Some("codex".into())
        )
    );
    Ok(())
}

#[tokio::test]
async fn a_launchers_first_prompt_is_not_the_operators() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex.cwd = "/work/app/.claude/worktrees/issue-6".into();
    codex.asks("turn-1", "review issue 6", "PASS").await?;
    codex.asks("turn-2", "are you sure?", "Yes.").await?;
    assert_eq!(
        codex.turns().await?,
        [
            turn("review issue 6", "launcher", 1),
            turn("are you sure?", "operator", 1)
        ]
    );
    let (kind, launcher, _) = codex.session_row().await?;
    assert_eq!(
        (kind.as_str(), launcher.as_deref()),
        ("stage", Some("temet_work"))
    );
    Ok(())
}

#[tokio::test]
async fn a_subagents_thread_opens_no_turn() -> anyhow::Result<()> {
    let Some(mut codex) = Codex::start(TUI).await? else {
        return Ok(());
    };
    codex.source = "subagent";
    codex
        .asks("turn-1", "look into the parser", "Done.")
        .await?;
    assert_eq!(codex.turns().await?, []);
    assert_eq!(codex.session_row().await?.0, "codex");
    Ok(())
}
