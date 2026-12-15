use chrono::Utc;
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::report_db_tests::{Served, serve};
use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::test_support::{acquire_ephemeral_db, seed_project};

const CONTAINER: &str = "/mnt/data/projects";

async fn get(base: &str, session: Uuid) -> anyhow::Result<Value> {
    let response = reqwest::get(format!("{base}/api/sessions/{session}/client-state")).await?;
    assert_eq!(response.status(), StatusCode::OK);
    Ok(response.json().await?)
}

struct Placed {
    session: Uuid,
    project_id: i64,
    project_uuid: Uuid,
    root: String,
}

async fn placed_session(pool: &PgPool, machine: Uuid) -> anyhow::Result<Placed> {
    let root = format!("/client-state-db/{}", Uuid::new_v4());
    let project_id = seed_project(pool, &root).await?;
    let location: Uuid = sqlx::query_scalar(
        "INSERT INTO projects.locations
             (location_uuid, project_id, machine_uuid, root_path, last_seen, created_at)
         VALUES (gen_random_uuid(), $1, $2, $3, now(), now())
         RETURNING location_uuid",
    )
    .bind(project_id)
    .bind(machine)
    .bind(&root)
    .fetch_one(pool)
    .await?;
    let session = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, machine_uuid, location_uuid, first_seen, last_seen, project_resolution)
         VALUES ($1, $2, $3, $4, now(), now(), 'git')",
    )
    .bind(session)
    .bind(project_id)
    .bind(machine)
    .bind(location)
    .execute(pool)
    .await?;
    let project_uuid =
        sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
            .bind(project_id)
            .fetch_one(pool)
            .await?;
    Ok(Placed {
        session,
        project_id,
        project_uuid,
        root,
    })
}

async fn host(served: &Served) -> anyhow::Result<Uuid> {
    let machine = served
        .persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test handle has no host machine"))?;
    crate::store::persistence::test_support::seed_machine(served.persist.pool(), machine).await?;
    Ok(machine)
}

#[tokio::test]
async fn client_state_project_follows_a_merge() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let pool = served.persist.pool();
    let placed = placed_session(pool, host(&served).await?).await?;
    let answer = get(&served.base, placed.session).await?;
    assert_eq!(answer["project"]["uuid"], json!(placed.project_uuid));
    assert_eq!(answer["project"]["root_path"], json!(placed.root));
    let survivor = seed_project(pool, &format!("/client-state-db/{}", Uuid::new_v4())).await?;
    sqlx::query(
        "UPDATE projects.projects SET merged_into_id = $2, merged_at = now() WHERE id = $1",
    )
    .bind(placed.project_id)
    .bind(survivor)
    .execute(pool)
    .await?;
    let survivor_uuid: Uuid =
        sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
            .bind(survivor)
            .fetch_one(pool)
            .await?;
    let answer = get(&served.base, placed.session).await?;
    assert_eq!(answer["project"]["uuid"], json!(survivor_uuid));
    assert_eq!(answer["project"]["id"], json!(survivor));
    served.db.cleanup().await
}

#[tokio::test]
async fn client_state_holds_unknown_after_a_reported_compaction() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let session = Uuid::new_v4();
    let id = session.to_string();
    crate::held_blocks::restore(&id, 1, Vec::new());
    assert_eq!(get(&served.base, session).await?["holds"], json!([]));
    let event = json!({
        "event_id": Uuid::new_v4(),
        "at_ms": (Utc::now() + chrono::Duration::seconds(5)).timestamp_millis(),
        "kind": "compacted",
    });
    reqwest::Client::new()
        .post(format!(
            "{}/api/sessions/{session}/client-report",
            served.base
        ))
        .json(&json!({ "events": [event] }))
        .send()
        .await?;
    let answer = get(&served.base, session).await?;
    assert_eq!(answer["holds"], Value::Null);
    assert_eq!(answer["context"]["cause"], json!("compacted"));
    served.db.cleanup().await
}

#[tokio::test]
async fn context_container_folder_body_uses_the_session_root() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let machine = persist
        .host_machine()
        .ok_or_else(|| anyhow::anyhow!("the test handle has no host machine"))?;
    crate::store::persistence::test_support::seed_machine(persist.pool(), machine).await?;
    let placed = placed_session(persist.pool(), machine).await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    persist.reload_location_index().await?;
    let session = placed.session.to_string();
    let test_database_limit = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let loaded = state
        .session_places
        .resolve(state.persist(), &session, test_database_limit);
    assert!(loaded.await.place().is_some());
    let place = crate::extract::signals::session_place(&state, &session).await;
    let root = crate::api::session_context::session_root(&state, place);
    assert_eq!(root, placed.root);
    assert_ne!(root, CONTAINER);
    assert!(crate::api::session_context::session_root(&state, None).is_empty());
    db.cleanup().await
}
