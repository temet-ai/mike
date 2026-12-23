use reqwest::StatusCode;
use serde_json::Value;
use uuid::Uuid;

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

const ROUTES: [&str; 2] = [
    "/api/operator-turns?limit=500",
    "/api/operator-turns/by-outcome?outcome=unknown&limit=500",
];

async fn get(base: &str, route: &str, session: &str) -> anyhow::Result<(StatusCode, String)> {
    let response = reqwest::get(format!("{base}{route}&session={session}")).await?;
    Ok((response.status(), response.text().await?))
}

fn sessions_of(body: &str) -> anyhow::Result<Vec<String>> {
    let turns: Vec<Value> = serde_json::from_str(body)?;
    Ok(turns
        .iter()
        .filter_map(|turn| turn["session_id"].as_str().map(str::to_owned))
        .collect())
}

#[tokio::test]
async fn operator_turn_lists_for_an_unknown_session_return_no_other_sessions_turns()
-> anyhow::Result<()> {
    let Some(bootstrap) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = bootstrap.acquire().await?;
    let persist = db.persist().await?;
    let known = Uuid::new_v4();
    let project = seed_project(persist.pool(), &format!("/turn-filter/{known}")).await?;
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(known)
    .bind(project)
    .execute(persist.pool())
    .await?;
    seed_session_turns(persist.pool(), &known.to_string(), project, 2).await?;
    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(persist);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = crate::app::inspect_router_on(state, listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });

    let known = known.to_string();
    for route in ROUTES {
        let (status, body) = get(&base, route, &known).await?;
        assert_eq!(status, StatusCode::OK, "{route}: {body}");
        assert_eq!(sessions_of(&body)?, vec![known.clone(); 2], "{route}");
        for unknown in [Uuid::new_v4().to_string().as_str(), &known[..8], ""] {
            let (status, body) = get(&base, route, unknown).await?;
            assert!(
                !body.contains(&known),
                "{route} answered {status} for {unknown:?} with the turns of another session"
            );
            assert_eq!(status, StatusCode::NOT_FOUND, "{route}: {body}");
        }
    }
    server.abort();
    db.cleanup().await
}
