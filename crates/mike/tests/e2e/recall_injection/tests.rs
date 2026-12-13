use crate::first_request_placement::{registered, registration_pending};
use crate::test_db;

use super::db::{
    insert_lesson_with_topic, insert_project, locate_project_at, project_id_of_location,
};
use super::fixtures::{body_with_recall_tag, ok_response, send_request};
use super::harness::boot_proxy_recall;

use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer};

use test_db::TestDb;

#[tokio::test]
async fn recall_injection_end_to_end() -> anyhow::Result<()> {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ok_response())
        .mount(&mock)
        .await;

    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping recall_injection_end_to_end");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db.database_url)
        .await?;

    sqlx::query(
        "INSERT INTO config.feature_toggles (key, enabled, operator_set) VALUES ('recall_injector', true, true)
         ON CONFLICT (key) DO UPDATE SET enabled = true, operator_set = true",
    )
    .execute(&pool)
    .await?;

    let (state, proxy_url, shutdown) =
        boot_proxy_recall(&mock.uri(), &db.database_url, true).await?;
    let client = reqwest::Client::new();

    let working_dir = "/Users/tester/projects/recall-e2e";
    let lesson_text = "ALWAYS use make targets, never raw cargo nextest in this repo";

    let project_id = insert_project(&pool, working_dir).await?;
    locate_project_at(&state, project_id, working_dir).await?;
    assert_eq!(
        project_id_of_location(&state, working_dir).await?,
        Some(project_id),
        "the seeded lesson's project must be reachable through the location recall keys on"
    );

    insert_lesson_with_topic(&pool, project_id, "warning", lesson_text, "make-targets").await?;

    let cwd = "/Users/tester/projects/recall-other";
    let other = insert_project(&pool, cwd).await?;
    locate_project_at(&state, other, cwd).await?;
    let wrong = "PROJECT-B private deployment instructions";
    insert_lesson_with_topic(&pool, other, "warning", wrong, "make-targets").await?;
    let managed = registered(&state, working_dir, project_id).await?;
    let body = body_with_recall_tag(cwd, "make-targets", "ok continue");
    let persist = state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("missing persistence"))?;
    let session = managed.parse()?;
    let watch = persist.watch_placement(session);
    let passive = watch.notify().notified();
    send_request(&client, &proxy_url, &managed, &body).await?;

    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    assert_eq!(received.len(), 1, "expected 1 forwarded request (recall)");

    let forwarded: Value = serde_json::from_slice(&received[0].body)?;
    assert_recall(&forwarded, lesson_text)?;
    assert!(!forwarded.to_string().contains(wrong));
    tokio::time::timeout(std::time::Duration::from_secs(5), passive).await?;
    let durable = persist.session_projects_of(&[session]).await?;
    assert_eq!(durable.len(), 1);
    assert_eq!(durable[0].1.map(|p| p.project_id), Some(project_id));
    assert_eq!(state.session_places.place(&managed), durable[0].1);

    let direct = registration_pending(&state);
    send_request(&client, &proxy_url, &direct, &body).await?;
    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    assert_eq!(received.len(), 2);
    let unplaced: Value = serde_json::from_slice(&received[1].body)?;
    assert_eq!(unplaced["messages"], body["messages"]);

    recall_injection_no_matching_lesson_forwards_unchanged(
        &state, &pool, &client, &proxy_url, &mock,
    )
    .await?;
    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}

fn assert_recall(forwarded: &Value, lesson_text: &str) -> anyhow::Result<()> {
    let messages = forwarded["messages"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("forwarded body missing messages array"))?;

    let last_msg = messages
        .last()
        .ok_or_else(|| anyhow::anyhow!("messages array is empty"))?;
    assert_eq!(
        last_msg["role"].as_str().unwrap_or(""),
        "user",
        "last message must be user"
    );

    let content = last_msg["content"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("last message content is not an array"))?;
    let last_block = content
        .last()
        .ok_or_else(|| anyhow::anyhow!("last message content is empty"))?;
    let block_text = last_block["text"].as_str().unwrap_or("");

    assert!(
        block_text.contains("<system-reminder source=\"proxy-recall\">"),
        "forwarded body must carry <system-reminder> block; got: {block_text}"
    );
    assert!(
        block_text.contains(lesson_text),
        "forwarded body must carry full lesson text (no truncation); got: {block_text}"
    );
    assert!(
        block_text.contains("[topic: make-targets]"),
        "forwarded body must include topic label; got: {block_text}"
    );

    Ok(())
}

#[tokio::test]
async fn recall_injection_disabled_forwards_body_unchanged() -> anyhow::Result<()> {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ok_response())
        .mount(&mock)
        .await;

    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!(
            "MIKE_TEST_ADMIN_URL unset; skipping recall_injection_disabled_forwards_body_unchanged"
        );
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db.database_url)
        .await?;

    sqlx::query(
        "INSERT INTO config.feature_toggles (key, enabled) VALUES ('recall_injector', false)
         ON CONFLICT (key) DO UPDATE SET enabled = EXCLUDED.enabled",
    )
    .execute(&pool)
    .await?;

    let (state, proxy_url, shutdown) =
        boot_proxy_recall(&mock.uri(), &db.database_url, false).await?;
    let client = reqwest::Client::new();

    let working_dir = "/Users/tester/projects/recall-disabled";

    let project_id = insert_project(&pool, working_dir).await?;
    locate_project_at(&state, project_id, working_dir).await?;
    insert_lesson_with_topic(
        &pool,
        project_id,
        "warning",
        "should not appear",
        "any-topic",
    )
    .await?;

    let session_id = registered(&state, working_dir, project_id).await?;
    send_request(
        &client,
        &proxy_url,
        &session_id,
        &body_with_recall_tag(working_dir, "any-topic", "ask me something"),
    )
    .await?;

    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    assert_eq!(received.len(), 1, "expected exactly 1 forwarded request");

    let forwarded: Value = serde_json::from_slice(&received[0].body)?;
    let messages = forwarded["messages"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("messages must be array"))?;
    let last_msg = messages
        .last()
        .ok_or_else(|| anyhow::anyhow!("messages must be non-empty"))?;
    let content = last_msg["content"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("content must be array"))?;
    let last_block = content
        .last()
        .ok_or_else(|| anyhow::anyhow!("content must be non-empty"))?;
    let block_text = last_block["text"].as_str().unwrap_or("");

    assert!(
        !block_text.contains("<system-reminder"),
        "disabled recall injector must NOT append a system-reminder; got: {block_text}"
    );
    assert!(
        !block_text.contains("should not appear"),
        "disabled recall injector must NOT inject lesson text; got: {block_text}"
    );

    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}

async fn recall_injection_no_matching_lesson_forwards_unchanged(
    state: &mike::state::AppState,
    pool: &sqlx::PgPool,
    client: &reqwest::Client,
    proxy_url: &str,
    mock: &MockServer,
) -> anyhow::Result<()> {
    mock.reset().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ok_response())
        .mount(mock)
        .await;
    let working_dir = "/Users/tester/projects/recall-no-match";

    let project_id = insert_project(pool, working_dir).await?;
    locate_project_at(state, project_id, working_dir).await?;

    let session_id = registered(state, working_dir, project_id).await?;
    let body = body_with_recall_tag(working_dir, "ghost-topic", "no match expected");
    let raw_body_bytes = serde_json::to_vec(&body)?;
    send_request(client, proxy_url, &session_id, &body).await?;

    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    assert_eq!(received.len(), 1, "expected exactly 1 forwarded request");

    let forwarded: Value = serde_json::from_slice(&received[0].body)?;
    let messages = forwarded["messages"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("messages must be array"))?;
    let last_msg = messages
        .last()
        .ok_or_else(|| anyhow::anyhow!("messages must be non-empty"))?;
    let content = last_msg["content"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("content must be array"))?;
    let last_block = content
        .last()
        .ok_or_else(|| anyhow::anyhow!("content must be non-empty"))?;
    let block_text = last_block["text"].as_str().unwrap_or("");

    assert!(
        !block_text.contains("<system-reminder"),
        "no matching lesson must not produce a system-reminder; got: {block_text}"
    );

    let original: Value = serde_json::from_slice(&raw_body_bytes)?;
    assert_eq!(
        forwarded["messages"], original["messages"],
        "messages array must be byte-identical when no match found"
    );

    Ok(())
}
