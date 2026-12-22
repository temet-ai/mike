use std::path::Path;
use std::process::Command;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, header};

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

struct Harness {
    base: String,
    router: axum::Router,
    client: reqwest::Client,
    handle: PersistHandle,
    machine: Uuid,
    db: TestDbHandle,
    server: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Harness {
    async fn boot() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let handle = db.persist().await?;
        let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
        state.persist = Some(handle.clone());
        let machine = Uuid::new_v4();
        crate::machine_state::join::join_as(&handle, machine, &format!("test-{machine}"), &[])
            .await?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let router = crate::app::inspect_router_on(state, listener.local_addr()?);
        let base = format!("http://{}", listener.local_addr()?);
        let served = router.clone();
        let server = tokio::spawn(async move { axum::serve(listener, served).await });
        Ok(Self {
            base,
            router,
            client: reqwest::Client::new(),
            handle,
            machine,
            db,
            server,
        })
    }

    async fn post(&self, route: &str, body: Value) -> anyhow::Result<Value> {
        let response = self
            .client
            .post(format!("{}{route}", self.base))
            .json(&body)
            .send()
            .await?;
        let status = response.status();
        let body: Value = response.json().await?;
        anyhow::ensure!(status.is_success(), "{route}: {status}: {body}");
        Ok(body)
    }

    async fn location(&self, name: &str, root: &str) -> anyhow::Result<Uuid> {
        let project = self
            .post("/api/knowledge/projects", json!({"name": name}))
            .await?;
        let location = self
            .post(
                "/api/knowledge/locations",
                json!({"project": project["project_uuid"], "machine_uuid": self.machine,
                       "root_path": root}),
            )
            .await?;
        Ok(serde_json::from_value(location["location_uuid"].clone())?)
    }

    async fn hook_register(&self, session: Uuid, cwd: &str) -> anyhow::Result<Value> {
        self.post(
            "/api/workspace/register",
            json!({"session_id": session, "cwd": cwd, "registered_via": "hook"}),
        )
        .await
    }

    async fn binding(&self, session: Uuid) -> anyhow::Result<(Option<Uuid>, String)> {
        Ok(sqlx::query_as(
            "SELECT location_uuid, project_resolution FROM sessions.sessions WHERE session_uuid = $1",
        )
        .bind(session)
        .fetch_one(self.handle.pool())
        .await?)
    }

    async fn cleanup(self) -> anyhow::Result<()> {
        self.server.abort();
        self.db.cleanup().await
    }
}

#[tokio::test]
async fn hook_register_cwd_inside_known_location_binds_it() -> anyhow::Result<()> {
    let harness = Harness::boot().await?;
    let location = harness
        .location("Repo", "/nonexistent/checkouts/repo")
        .await?;
    let session = Uuid::new_v4();

    let body = harness
        .hook_register(session, "/nonexistent/checkouts/repo/crates")
        .await?;

    assert!(body["project_path"].is_string(), "{body}");
    assert_eq!(
        harness.binding(session).await?,
        (Some(location), "location".to_string())
    );
    harness.cleanup().await
}

#[tokio::test]
async fn hook_register_scratchpad_cwd_takes_parent_sessions_location() -> anyhow::Result<()> {
    let harness = Harness::boot().await?;
    let location = harness
        .location("Kit", "/nonexistent/checkouts/kit")
        .await?;
    let parent = Uuid::new_v4();
    harness
        .hook_register(parent, "/nonexistent/checkouts/kit")
        .await?;
    let child = Uuid::new_v4();
    let scratch = format!(
        "/nonexistent/.claude/.cache/tmp/claude-1000/-checkouts-kit/{parent}/scratchpad/bench"
    );

    harness.hook_register(child, &scratch).await?;

    assert_eq!(harness.binding(child).await?.0, Some(location));
    harness.cleanup().await
}

#[tokio::test]
async fn hook_register_under_folder_of_projects_stays_unresolved() -> anyhow::Result<()> {
    let harness = Harness::boot().await?;
    harness.location("Folder", "/nonexistent/projects").await?;
    harness
        .location("Inner", "/nonexistent/projects/inner")
        .await?;
    let session = Uuid::new_v4();

    let body = harness
        .hook_register(session, "/nonexistent/projects/elsewhere")
        .await?;

    assert!(body["project_path"].is_null(), "{body}");
    assert_eq!(
        harness.binding(session).await?,
        (None, "unresolved".to_string())
    );
    harness.cleanup().await
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.email=t@example.com", "-c", "user.name=t"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

async fn unplaced_session_with_a_request(harness: &Harness, cwd: &str) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    sqlx::query(
        "WITH session AS (
             INSERT INTO sessions.sessions
                 (session_uuid, project_id, cwd, machine_uuid, project_resolution, first_seen, last_seen)
             VALUES ($1, projects.sentinel_id(), $2, $3, 'unresolved', now(), now())
             RETURNING id, project_id
         )
         INSERT INTO requests.requests
             (session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
              status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
              created_at, completed_at)
         SELECT s.id, s.project_id, rm.id, '/v1/messages', false, 1, false, rs.id, '{}'::jsonb,
                '', '', rtt.id, rto.id, now(), now()
           FROM session s, requests.methods rm, requests.statuses rs,
                requests.turn_types rtt, requests.turn_origins rto
          WHERE rm.code = 'POST' AND rs.code = 'complete'
            AND rtt.code = 'user_prompt' AND rto.code = 'primary'",
    )
    .bind(session)
    .bind(cwd)
    .bind(harness.machine)
    .execute(harness.handle.pool())
    .await?;
    Ok(session)
}

async fn wait_for<F>(what: &str, mut ready: impl FnMut() -> F) -> anyhow::Result<()>
where
    F: Future<Output = anyhow::Result<bool>>,
{
    for _ in 0..500 {
        if ready().await? {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    anyhow::bail!("{what} did not happen within 5 seconds")
}

async fn registration_saved(harness: &Harness, session: Uuid) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM workspace.session_registrations r
                          JOIN sessions.sessions s ON s.id = r.session_id
                         WHERE s.session_uuid = $1)",
    )
    .bind(session)
    .fetch_one(harness.handle.pool())
    .await?)
}

async fn placed_with_its_request(
    harness: &Harness,
    session: Uuid,
    location: Uuid,
) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sessions.sessions s
                          JOIN projects.locations l ON l.location_uuid = s.location_uuid
                          JOIN requests.requests r
                            ON r.session_id = s.id AND r.project_id = l.project_id
                         WHERE s.session_uuid = $1 AND l.location_uuid = $2
                           AND s.project_id = l.project_id)",
    )
    .bind(session)
    .bind(location)
    .fetch_one(harness.handle.pool())
    .await?)
}

#[tokio::test]
async fn hook_registration_places_its_session_after_the_client_hangs_up() -> anyhow::Result<()> {
    let harness = Harness::boot().await?;
    let folder = tempfile::Builder::new()
        .prefix("hang-up-")
        .tempdir_in(crate::store::persistence::test_support::crate_dir())?;
    let root = std::fs::canonicalize(folder.path())?;
    git(&root, &["init", "-q"])?;
    git(&root, &["commit", "-q", "--allow-empty", "-m", "init"])?;
    let location = harness.location("Hang up", &root.to_string_lossy()).await?;
    git(
        &root,
        &["worktree", "add", "-q", ".claude/worktrees/issue-1"],
    )?;
    let worktree = root.join(".claude/worktrees/issue-1");
    let cwd = worktree.to_string_lossy();
    let session = unplaced_session_with_a_request(&harness, &cwd).await?;

    let mut held = harness.handle.pool().begin().await?;
    sqlx::query(
        "SELECT r.id FROM requests.requests r JOIN sessions.sessions s ON s.id = r.session_id
          WHERE s.session_uuid = $1 FOR UPDATE OF r",
    )
    .bind(session)
    .fetch_one(&mut *held)
    .await?;
    let request = Request::post("/api/workspace/register")
        .header(header::HOST, harness.base.trim_start_matches("http://"))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"session_id": session, "cwd": cwd, "registered_via": "hook"}).to_string(),
        ))?;
    let client = tokio::spawn(harness.router.clone().oneshot(request));
    wait_for("the registration", || registration_saved(&harness, session)).await?;
    client.abort();
    assert!(client.await.is_err_and(|error| error.is_cancelled()));
    assert!(!placed_with_its_request(&harness, session, location).await?);
    held.rollback().await?;

    wait_for("the placement", || {
        placed_with_its_request(&harness, session, location)
    })
    .await?;
    harness.cleanup().await
}
