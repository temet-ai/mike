use chrono::Utc;
use reqwest::StatusCode;
use serde_json::Value;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::session_state::contexts::{ClientCause, ClientEvent, Reporter};
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    TestDbHandle, acquire_ephemeral_db, seed_named_machine, seed_project,
};

pub(super) struct Served {
    pub db: TestDbHandle,
    pub persist: PersistHandle,
    pub base: String,
    pub server: tokio::task::JoinHandle<std::io::Result<()>>,
}

pub(super) async fn serve() -> anyhow::Result<Option<Served>> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(None);
    };
    let persist = db.persist().await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    Ok(Some(Served {
        db,
        persist,
        base,
        server,
    }))
}

pub(super) async fn get(base: &str, path: &str) -> anyhow::Result<(StatusCode, Value)> {
    let response = reqwest::get(format!("{base}{path}")).await?;
    let status = response.status();
    let body = response.json().await.unwrap_or(Value::Null);
    Ok((status, body))
}

async fn seeded_session(persist: &PersistHandle) -> anyhow::Result<(Uuid, i64)> {
    let project = seed_project(persist.pool(), "/state-routes-db/project").await?;
    let session = Uuid::new_v4();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions
             (session_uuid, project_id, first_seen, last_seen, kind, kind_rule, client, model)
         VALUES ($1, $2, now() - interval '2 hours', now(), 'interactive', 'entrypoint_cli',
                 'claude', 'claude-opus-5')
         RETURNING id",
    )
    .bind(session)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, created_at)
         SELECT 'session_judge', 'test-model', o, $1, 'session_judge', now() - interval '1 hour'
           FROM unnest(ARRAY['ok', 'ok', 'refused_session_cap']) AS o",
    )
    .bind(id)
    .execute(persist.pool())
    .await?;
    let event = ClientEvent {
        event_id: Uuid::new_v4(),
        at: Utc::now(),
    };
    persist
        .record_context_start(id, ClientCause::Compacted, Reporter::Tether, event)
        .await?;
    Ok((session, id))
}

#[tokio::test]
async fn session_state_route_matches_session_view() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let (session, id) = seeded_session(&served.persist).await?;
    let views = served.persist.actor_views(&[id]).await?;
    let current: i64 = sqlx::query_scalar("SELECT id FROM state.current_context($1)")
        .bind(id)
        .fetch_one(served.persist.pool())
        .await?;
    let (by_uuid_status, by_uuid) =
        get(&served.base, &format!("/api/sessions/{session}/state")).await?;
    let (by_id_status, by_id) = get(&served.base, &format!("/api/sessions/{id}/state")).await?;
    served.server.abort();
    served.db.cleanup().await?;

    let view = views
        .first()
        .ok_or_else(|| anyhow::anyhow!("no SessionView"))?;
    assert_eq!(by_uuid_status, StatusCode::OK, "{by_uuid}");
    assert_eq!(by_id_status, StatusCode::OK, "{by_id}");
    assert_eq!(by_uuid["session"]["id"], id);
    assert_eq!(by_uuid["session"]["kind"], "interactive");
    assert_eq!(by_uuid["lifecycle"]["lifecycle"], view.lifecycle.as_str());
    assert_eq!(
        by_uuid["lifecycle"]["last_active_at"],
        serde_json::to_value(view.last_active_at)?
    );
    assert_eq!(by_uuid["actors"]["calls_24h"], view.calls_24h);
    assert_eq!(view.calls_24h, 2);
    assert_eq!(by_uuid["context"]["id"], current);
    assert_eq!(by_id["context"]["id"], current);
    Ok(())
}

#[tokio::test]
async fn session_state_route_unknown_session_is_404() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let (unknown, _) = get(
        &served.base,
        &format!("/api/sessions/{}/state", Uuid::new_v4()),
    )
    .await?;
    let (garbled, _) = get(&served.base, "/api/sessions/not-a-session/state").await?;
    served.server.abort();
    served.db.cleanup().await?;

    assert_eq!(unknown, StatusCode::NOT_FOUND);
    assert_eq!(garbled, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn machines_route_matches_machines_now() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let machine = Uuid::new_v4();
    seed_named_machine(served.persist.pool(), machine, "routehost").await?;
    let expected = served.persist.machines_now().await?;
    let (status, listed) = get(&served.base, "/api/machines").await?;
    let (one_status, one) = get(&served.base, "/api/machines/RouteHost").await?;
    let (missing, _) = get(&served.base, "/api/machines/no-such-machine").await?;
    served.server.abort();
    served.db.cleanup().await?;

    assert_eq!(status, StatusCode::OK, "{listed}");
    let identity = |rows: &Value| -> Vec<(Value, Value, Value)> {
        rows.as_array()
            .map(|rows| {
                rows.iter()
                    .map(|row| {
                        (
                            row["machine_uuid"].clone(),
                            row["name"].clone(),
                            row["build_sha"].clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    assert_eq!(
        identity(&listed),
        identity(&serde_json::to_value(&expected)?)
    );
    assert!(expected.iter().any(|row| row.machine_uuid == machine));
    assert_eq!(one_status, StatusCode::OK);
    assert_eq!(one["machine_uuid"], machine.to_string());
    assert_eq!(missing, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn mike_state_status_matches_health() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let (health_status, health) = get(&served.base, "/api/health").await?;
    let (mike_status, mike) = get(&served.base, "/api/mike/state").await?;
    served.server.abort();
    served.db.cleanup().await?;

    assert_eq!(health_status, StatusCode::OK);
    assert_eq!(mike_status, StatusCode::OK, "{mike}");
    assert_eq!(mike["status"], health["status"]);
    assert!(mike["alerts"].is_array());
    assert_eq!(mike["state"]["settings"], health["state"]["settings"]);
    Ok(())
}
