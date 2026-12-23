use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};
use crate::store::persistence::workspace::RegisterWorkspaceSession;

const INSPECT_ADDR: &str = "127.0.0.1:9989";

const SERVES: [&str; 7] = [
    "self_identity",
    "workspace_briefing",
    "change_record_tail",
    "reminders",
    "git_read_hint",
    "memory_keeper",
    "lessons",
];

struct Env {
    db: TestDbHandle,
    state: AppState,
    persist: PersistHandle,
    _upstream: MockServer,
    proxy_url: String,
    project: String,
}

struct Block {
    stage: String,
    text: String,
}

impl Env {
    async fn boot() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let upstream = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "msg_test", "type": "message", "role": "assistant",
                "content": [{"type": "text", "text": "ok"}],
                "model": "claude-test", "stop_reason": "end_turn",
                "usage": {"input_tokens": 1, "output_tokens": 1}
            })))
            .mount(&upstream)
            .await;
        let config = ProxyConfig::try_parse_from([
            "mike",
            "--upstream-url",
            &upstream.uri(),
            "--proxy-listen-addr",
            "127.0.0.1:0",
            "--inspect-listen-addr",
            INSPECT_ADDR,
            "--persist-enabled",
            "1",
            "--database-url",
            &db.database_url,
        ])?;
        let state = AppState::new(config).await?;
        crate::state::serve_every_stage_for_tests(&state);
        let mut toggles = (*state.in_force.toggles()).clone();
        toggles.self_identity_reminder = true;
        toggles.workspace_briefing = true;
        state.in_force.set_toggles(toggles);
        let persist = state
            .persist()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("persist_enabled config must yield a PersistHandle"))?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let proxy_url = format!("http://{}", listener.local_addr()?);
        let router = crate::app::proxy_router(state.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        let machine = persist
            .host_machine()
            .ok_or_else(|| anyhow::anyhow!("the proxy state must record its host machine"))?;
        let project = format!("/srv/fork-context-repeat-{}", Uuid::new_v4());
        let defined = persist
            .define_knowledge_project(&project, Uuid::new_v4())
            .await?;
        let added = persist.add_location(defined.id, machine, &project).await?;
        anyhow::ensure!(added.location().is_some(), "{project}: {added:?}");
        Ok(Self {
            db,
            state,
            persist,
            _upstream: upstream,
            proxy_url,
            project,
        })
    }

    async fn registered(&self, goal: &str) -> anyhow::Result<Uuid> {
        let session = Uuid::new_v4();
        self.persist
            .register_workspace_session(RegisterWorkspaceSession {
                session_uuid: session,
                project_path: Some(&self.project),
                cwd: &self.project,
                worktree: None,
                registered_via: "rest",
                intent: Some((goal, "")),
                role: None,
                name: None,
                instructions: None,
                pid: None,
            })
            .await?;
        Ok(session)
    }

    async fn take_context(&self, session: Uuid, earlier: &[String]) -> anyhow::Result<Vec<Block>> {
        crate::reminders::workspace_briefing::render_workspace_briefing(
            &self.state,
            &session.to_string(),
            &self.project,
        )
        .await
        .map_err(|outcome| {
            let reason = outcome.early_reason_code().unwrap_or("delivered");
            anyhow::anyhow!("the briefing must render for {session}: {reason}")
        })?;
        let body = json!({
            "project": self.project,
            "cwd": self.project,
            "serves": SERVES,
            "earlier": earlier,
        });
        let response = crate::api::manifest::inspect_router(self.state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/sessions/{session}/context"))
                    .header(header::HOST, INSPECT_ADDR)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::to_vec(&body)?))?,
            )
            .await?;
        anyhow::ensure!(
            response.status() == StatusCode::OK,
            "context answered {}",
            response.status()
        );
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
        let answer: Value = serde_json::from_slice(&bytes)?;
        Ok(answer["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|block| Block {
                stage: block["stage"].as_str().unwrap_or_default().to_owned(),
                text: block["text"].as_str().unwrap_or_default().to_owned(),
            })
            .collect())
    }

    async fn first_request(
        &self,
        session: Uuid,
        history: &str,
        prompt_context: &str,
    ) -> anyhow::Result<()> {
        let body = json!({
            "model": "claude-test",
            "max_tokens": 16,
            "thread": {"type": "create"},
            "messages": [
                {"role": "user", "content": [
                    {"type": "text", "text": history},
                    {"type": "text", "text": "Get ready, then reply: ready"},
                ]},
                {"role": "assistant", "content": [{"type": "text", "text": "ready"}]},
                {"role": "user", "content": [
                    {"type": "text", "text": prompt_context},
                    {"type": "text", "text": "Where is the briefing built?"},
                ]},
            ],
        });
        let response = reqwest::Client::new()
            .post(format!("{}/v1/messages", self.proxy_url))
            .header("x-claude-code-session-id", session.to_string())
            .header("content-type", "application/json")
            .body(body.to_string())
            .send()
            .await?;
        anyhow::ensure!(
            response.status().is_success(),
            "proxy answered {}",
            response.status()
        );
        response.bytes().await?;
        Ok(())
    }

    async fn repeated_sources(&self, session: Uuid) -> anyhow::Result<Vec<String>> {
        let started = Instant::now();
        loop {
            let rows: Vec<(String, Option<i64>)> = sqlx::query_as(
                "SELECT source, repeat_of_request_id FROM requests.injected_blocks
                  WHERE session_uuid = $1 ORDER BY source",
            )
            .bind(session)
            .fetch_all(self.persist.pool())
            .await?;
            if !rows.is_empty() {
                return Ok(rows
                    .into_iter()
                    .filter(|(_, repeat_of)| repeat_of.is_some())
                    .map(|(source, _)| source)
                    .collect());
            }
            anyhow::ensure!(
                started.elapsed() < Duration::from_secs(10),
                "no injected_blocks rows were written for {session}"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    async fn cleanup(self) -> anyhow::Result<()> {
        self.state.shutdown().cancel();
        self.db.cleanup().await
    }
}

fn as_hook_context(blocks: &[Block]) -> String {
    let joined = blocks
        .iter()
        .map(|block| block.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        .replace("<system-reminder", "&lt;system-reminder")
        .replace("</system-reminder>", "&lt;/system-reminder>");
    format!(
        "<system-reminder>\nprompt.submit hook additional context: {joined}\n</system-reminder>"
    )
}

fn stages(blocks: &[Block]) -> Vec<&str> {
    blocks.iter().map(|block| block.stage.as_str()).collect()
}

#[tokio::test]
async fn a_fork_that_passes_its_history_takes_none_of_the_blocks_it_already_holds()
-> anyhow::Result<()> {
    let env = Env::boot().await?;
    env.registered("a peer at work").await?;
    let parent = env
        .take_context(env.registered("the warm session").await?, &[])
        .await?;
    anyhow::ensure!(
        stages(&parent).contains(&"workspace_protocol")
            && stages(&parent).contains(&"workspace_briefing"),
        "the parent must be handed the protocol and the briefing: {:?}",
        stages(&parent)
    );
    let history = as_hook_context(&parent);

    let fork = env.registered("a forked investigator").await?;
    let handed = env
        .take_context(fork, std::slice::from_ref(&history))
        .await?;
    assert_eq!(
        stages(&handed),
        ["self_identity", "workspace_identity"],
        "a fork is told its own id and nothing its history carries"
    );
    assert!(
        handed
            .iter()
            .all(|block| block.text.contains(&fork.to_string()))
    );
    env.first_request(fork, &history, &as_hook_context(&handed))
        .await?;
    assert_eq!(env.repeated_sources(fork).await?, Vec::<String>::new());

    let unaware = env.registered("a fork from an older tether").await?;
    let handed = env.take_context(unaware, &[]).await?;
    env.first_request(unaware, &history, &as_hook_context(&handed))
        .await?;
    assert!(
        env.repeated_sources(unaware)
            .await?
            .contains(&"proxy-workspace-protocol".to_owned()),
        "a fork that passes no history still shows the protocol repeated, so the check above can see one"
    );
    env.cleanup().await
}
