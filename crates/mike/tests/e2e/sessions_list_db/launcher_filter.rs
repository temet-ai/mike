use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};
use uuid::Uuid;

use super::support::mount_upstream;
use crate::anthropic_fixtures::RequestBody;
use crate::common::wait_for;
use crate::db_helpers::start_proxy_with_db;

const ORIGIN: &str = "x-session-origin";

async fn start_session(proxy_url: &str, origin: Option<&str>) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    let mut request = reqwest::Client::new()
        .post(format!("{proxy_url}/v1/messages"))
        .header("x-claude-code-session-id", session.to_string())
        .header("user-agent", "claude-cli/2.1.77 (external, cli)")
        .header("x-api-key", "sk-test")
        .header("anthropic-version", "2023-06-01")
        .json(&RequestBody::default().content("hi").max_tokens(4).build());
    if let Some(origin) = origin {
        request = request.header(ORIGIN, format!("{origin}; session={session}"));
    }
    let response = request.send().await?;
    anyhow::ensure!(response.status() == 200, "{}", response.status());
    response.bytes().await?;
    Ok(session)
}

async fn get(url: &str) -> anyhow::Result<(u16, Value)> {
    let response = reqwest::get(url).await?;
    Ok((response.status().as_u16(), response.json().await?))
}

fn ids(rows: &Value) -> BTreeSet<String> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect()
}

fn set(sessions: &[Uuid]) -> BTreeSet<String> {
    sessions.iter().map(Uuid::to_string).collect()
}

#[tokio::test]
async fn sessions_routes_return_and_filter_by_who_started_each_session() -> anyhow::Result<()> {
    let upstream = mount_upstream().await;
    let Some(proxy) = start_proxy_with_db(&upstream.uri()).await? else {
        return Ok(());
    };
    let (proxy_url, inspect_url, shutdown, pool, test_db) = proxy.into_parts();
    let review = start_session(
        &proxy_url,
        Some("launcher=temet_work; issue=temet-ai/mike#629; stage=review; role=reviewer"),
    )
    .await?;
    let ask = start_session(&proxy_url, Some("launcher=ask_kit; kit=code")).await?;
    let person = start_session(&proxy_url, None).await?;
    let list = format!("{inspect_url}/api/sessions");
    let all = set(&[review, ask, person]);
    let captured = wait_for(Duration::from_secs(10), || async {
        get(&list).await.is_ok_and(|(_, rows)| ids(&rows) == all)
    })
    .await;
    assert!(captured, "the three sessions were not captured");

    for (query, expected) in [
        ("launcher=temet_work", vec![review]),
        ("launcher=temet_work&launcher=ask_kit", vec![review, ask]),
        ("launcher=temet_work,person", vec![review, person]),
        ("issue=temet-ai/mike%23629", vec![review]),
        ("issue=mike%23629&launcher=temet_work", vec![review]),
        ("issue=mike%2362", vec![]),
    ] {
        let (status, rows) = get(&format!("{list}?{query}")).await?;
        assert_eq!(status, 200, "{query}: {rows}");
        assert_eq!(ids(&rows), set(&expected), "{query}");
    }
    let (status, refused) = get(&format!("{list}?launcher=robot")).await?;
    assert_eq!(status, 400, "{refused}");

    let (_, rows) = get(&format!("{list}?launcher=temet_work")).await?;
    let (_, state) = get(&format!("{list}/{review}/state")).await?;
    let (_, head) = get(&format!("{list}/{review}/head")).await?;
    for (route, row) in [
        ("list", &rows[0]),
        ("state", &state["session"]),
        ("head", &head),
    ] {
        assert_eq!(row["launcher"], "temet_work", "{route}: {row}");
        assert_eq!(row["launched_for"]["issue"], "temet-ai/mike#629", "{route}");
        assert_eq!(row["launched_for"]["stage"], "review", "{route}");
        assert_eq!(row["launched_for"]["role"], "reviewer", "{route}");
    }
    assert_eq!(state["session"]["launcher_rule"], "header");
    let (_, person_state) = get(&format!("{list}/{person}/state")).await?;
    assert_eq!(person_state["session"]["launcher"], "person");
    assert_eq!(person_state["session"]["launched_for"], json!(null));

    let forwarded = upstream.received_requests().await.unwrap_or_default();
    assert_eq!(forwarded.len(), 3);
    assert!(forwarded.iter().all(|r| !r.headers.contains_key(ORIGIN)));

    shutdown.cancel();
    pool.close().await;
    test_db.cleanup().await?;
    Ok(())
}
