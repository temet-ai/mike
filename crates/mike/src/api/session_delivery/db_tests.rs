use serde_json::{Value, json};
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

#[tokio::test]
async fn delivery_names_an_instance_whose_agent_is_unresolved() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = PersistHandle::connect(&db.database_url).await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let client = reqwest::Client::new();

    let session = Uuid::new_v4();
    let registered = client
        .post(format!("{base}/api/workspace/register"))
        .json(&json!({"session_id": session, "cwd": "/nonexistent/delivery", "registered_via": "hook"}))
        .send()
        .await?;
    anyhow::ensure!(
        registered.status().is_success(),
        "register: {}",
        registered.status()
    );
    let session_id: i64 =
        sqlx::query_scalar("SELECT id FROM sessions.sessions WHERE session_uuid = $1")
            .bind(session)
            .fetch_one(handle.pool())
            .await?;
    let agent_id: i64 = sqlx::query_scalar(
        "INSERT INTO agents.agents (name) VALUES ('rust-developer') RETURNING id",
    )
    .fetch_one(handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO agents.instances (session_id, subagent_persona, agent_id)
         VALUES ($1, 'Rust Development Expert', $2), ($1, NULL, NULL)",
    )
    .bind(session_id)
    .bind(agent_id)
    .execute(handle.pool())
    .await?;

    let response = client
        .get(format!("{base}/api/sessions/{session}/delivery"))
        .send()
        .await?;
    let status = response.status();
    let body: Value = response.json().await?;
    server.abort();
    db.cleanup().await?;

    assert!(status.is_success(), "delivery: {status}: {body}");
    assert_eq!(
        body["profile"]["agents"],
        json!([
            {"persona": "Rust Development Expert", "agent_name": "rust-developer",
             "first_request_id": null, "started_at": null},
            {"persona": null, "agent_name": null, "first_request_id": null, "started_at": null}
        ])
    );
    Ok(())
}
