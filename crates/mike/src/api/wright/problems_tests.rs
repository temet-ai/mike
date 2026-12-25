use chrono::Utc;
use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::config::ProxyConfig;
use crate::state::AppState;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;
use crate::store::persistence::web_repo::WebPersist as _;
use crate::wright::{CheckOutcome, CheckRun, Finding};

const HEALED: &str = "query 11: WITH shared AS (SELECT 1)";
const STILL_OPEN: &str = "query 12: WITH shared AS (SELECT 1)";
const ALONE: &str = "query 13: SELECT alone";
const NOT_SORTED_YET: &str = "query 14: SELECT newcomer";

async fn pass_finds(handle: &PersistHandle, resources: &[&str]) -> anyhow::Result<()> {
    let outcome = CheckOutcome::Complete(
        resources
            .iter()
            .map(|resource| Finding {
                scope: "query".to_owned(),
                resource: (*resource).to_owned(),
                evidence: json!({}),
            })
            .collect(),
    );
    handle
        .web()
        .record_wright_run(&CheckRun {
            check: "slow_queries",
            source: "capture_db",
            cadence: "regular",
            started_at: Utc::now(),
            outcome: &outcome,
            machine: None,
        })
        .await?;
    Ok(())
}

async fn cause_in_the_table(handle: &PersistHandle, resource: &str) -> anyhow::Result<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT cause_id FROM wright.problems WHERE resource = $1")
            .bind(resource)
            .fetch_one(handle.pool())
            .await?,
    )
}

async fn get(base: &str, path: &str) -> anyhow::Result<Value> {
    let response = reqwest::get(format!("{base}{path}")).await?;
    let status = response.status();
    let body: Value = response.json().await?;
    anyhow::ensure!(status == StatusCode::OK, "{path} answered {status}: {body}");
    Ok(body)
}

fn named<'a>(problems: &'a Value, resource: &str) -> anyhow::Result<&'a Value> {
    problems
        .as_array()
        .into_iter()
        .flatten()
        .find(|problem| problem["resource"] == resource)
        .ok_or_else(|| anyhow::anyhow!("{resource} is not in {problems}"))
}

fn sent_cause(problem: &Value) -> anyhow::Result<Option<i64>> {
    let sent = problem
        .get("cause_id")
        .ok_or_else(|| anyhow::anyhow!("no cause_id in {problem}"))?;
    Ok(serde_json::from_value(sent.clone())?)
}

#[tokio::test]
async fn the_three_problem_routes_send_the_cause_of_open_healed_and_unsorted_problems()
-> anyhow::Result<()> {
    let db = acquire_ephemeral_db()
        .await?
        .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
    let handle = db.persist().await?;
    pass_finds(&handle, &[HEALED, STILL_OPEN, ALONE]).await?;
    handle.web().assign_wright_causes().await?;
    pass_finds(&handle, &[STILL_OPEN, ALONE, NOT_SORTED_YET]).await?;
    let shared = cause_in_the_table(&handle, STILL_OPEN)
        .await?
        .ok_or_else(|| anyhow::anyhow!("{STILL_OPEN} has no cause"))?;
    let alone = cause_in_the_table(&handle, ALONE).await?;
    assert!(alone.is_some_and(|cause| cause != shared), "{alone:?}");

    let mut state = AppState::new(ProxyConfig::for_tests_in_memory()).await?;
    state.persist = Some(handle.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let base = format!("http://{address}");
    let router = crate::app::inspect_router_on(state, address);
    let server = tokio::spawn(async move { axum::serve(listener, router).await });

    let listed = get(&base, "/api/wright/problems").await?;
    for (resource, problem_state, cause) in [
        (HEALED, "healthy", Some(shared)),
        (STILL_OPEN, "open", Some(shared)),
        (ALONE, "open", alone),
        (NOT_SORTED_YET, "open", None),
    ] {
        let row = named(&listed["problems"], resource)?;
        assert_eq!(row["state"], problem_state, "{resource}");
        assert_eq!(sent_cause(row)?, cause, "list: {resource}");
        let one = get(&base, &format!("/api/wright/problems/{}", row["id"])).await?;
        assert_eq!(sent_cause(&one["problem"])?, cause, "one: {resource}");
    }

    let members = get(&base, &format!("/api/wright/causes/{shared}/problems")).await?;
    assert_eq!(
        members["problems"].as_array().map(Vec::len),
        Some(1),
        "{members}"
    );
    let member = named(&members["problems"], STILL_OPEN)?;
    assert_eq!(sent_cause(member)?, Some(shared), "members: {STILL_OPEN}");

    server.abort();
    db.cleanup().await
}
