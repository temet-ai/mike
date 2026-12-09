use crate::test_db;

use mike::state::AppState;
use serde_json::Value;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer};

use test_db::TestDb;

use super::support::{
    body_with_working_dir, boot_proxy, create_project, insert_lesson, locate_project_at,
    ok_response, project_id_of_location, send_request,
};

fn last_block_text(body: &Value) -> anyhow::Result<&str> {
    body["messages"]
        .as_array()
        .and_then(|msgs| msgs.last())
        .and_then(|m| m["content"].as_array())
        .and_then(|content| content.last())
        .and_then(|b| b["text"].as_str())
        .ok_or_else(|| anyhow::anyhow!("forwarded body missing appended content block: {body}"))
}

async fn run_first_request_scenario(
    state: &AppState,
    pool: &PgPool,
    client: &reqwest::Client,
    proxy_url: &str,
    mock: &MockServer,
) -> anyhow::Result<()> {
    let working_dir = "/Users/tester/projects/lesson-inject-demo";
    let lesson_text = "ALWAYS run make targets, never raw cargo nextest in this repo";

    let session_a = uuid::Uuid::new_v4().to_string();
    send_request(
        client,
        proxy_url,
        &session_a,
        &body_with_working_dir(working_dir, "first turn"),
    )
    .await?;

    let project_id = create_project(pool, working_dir).await?;
    locate_project_at(state, project_id, working_dir).await?;
    assert_eq!(
        project_id_of_location(state, working_dir).await?,
        Some(project_id),
        "the seeded lesson's project must be reachable through the location injection keys on"
    );

    insert_lesson(pool, project_id, "correction", lesson_text, "daily").await?;
    mike::lesson_worker::refresh_lesson_cache(state).await;

    let snap = state.injectable_lessons(Some(project_id));
    assert_eq!(snap.len(), 1, "snapshot must hold the seeded lesson");
    assert_eq!(snap[0].text, lesson_text);

    let session_b = uuid::Uuid::new_v4().to_string();
    send_request(
        client,
        proxy_url,
        &session_b,
        &body_with_working_dir(working_dir, "run cargo nextest in this repo"),
    )
    .await?;

    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    let forwarded: Value = serde_json::from_slice(
        &received
            .last()
            .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?
            .body,
    )?;
    let text = last_block_text(&forwarded)?;
    assert!(
        text.contains(lesson_text),
        "gate-4: the real project's lesson MUST appear in the forwarded body, got: {text}"
    );
    assert!(
        text.contains("<system-reminder source=\"proxy-lessons\">"),
        "forwarded body must carry the proxy-lessons reminder block, got: {text}"
    );
    Ok(())
}

#[tokio::test]
async fn lessons_injected_on_the_first_request_in_a_located_project() -> anyhow::Result<()> {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ok_response())
        .mount(&mock)
        .await;

    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!(
            "MIKE_TEST_ADMIN_URL unset; skipping lessons_injected_on_the_first_request_in_a_located_project"
        );
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db.database_url)
        .await?;

    sqlx::query(
        "INSERT INTO config.settings (key, value) VALUES ($1, $2::text::jsonb)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
    )
    .bind("reminders.inject_lessons")
    .bind("true")
    .execute(&pool)
    .await?;

    let (state, proxy_url, shutdown) = boot_proxy(&mock.uri(), &db.database_url).await?;
    let client = reqwest::Client::new();

    run_first_request_scenario(&state, &pool, &client, &proxy_url, &mock).await?;

    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
