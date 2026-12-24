use crate::first_request_placement::{registered, registration_pending};
use crate::test_db;

use mike::state::AppState;
use serde_json::Value;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer};

use test_db::TestDb;

use super::continued_request::{Located, new_prompt_alone_is_matched_with_the_earlier_one};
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

const PROJECT_A: &str = "/Users/tester/projects/lesson-inject-demo";
const PROJECT_B: &str = "/Users/tester/projects/lesson-inject-other";
const LESSON_A: &str = "ALWAYS run make targets, never raw cargo nextest in this repo";
const LESSON_B: &str = "PROJECT-B run cargo nextest in this repo";

async fn seed_lessons(state: &AppState, pool: &PgPool) -> anyhow::Result<i64> {
    let other = create_project(pool, PROJECT_B).await?;
    locate_project_at(state, other, PROJECT_B).await?;
    insert_lesson(pool, other, "correction", LESSON_B, "daily").await?;
    let project_id = create_project(pool, PROJECT_A).await?;
    locate_project_at(state, project_id, PROJECT_A).await?;
    assert_eq!(
        project_id_of_location(state, PROJECT_A).await?,
        Some(project_id)
    );
    insert_lesson(pool, project_id, "correction", LESSON_A, "daily").await?;
    mike::lesson_worker::refresh_lesson_cache(state).await;
    let snap = state.injectable_lessons(Some(project_id));
    assert_eq!(snap.len(), 1, "snapshot must hold the seeded lesson");
    assert_eq!(snap[0].text, LESSON_A);
    Ok(project_id)
}

async fn run_first_request_scenario(
    state: &AppState,
    pool: &PgPool,
    client: &reqwest::Client,
    proxy_url: &str,
    mock: &MockServer,
) -> anyhow::Result<i64> {
    let project_id = seed_lessons(state, pool).await?;
    let body = body_with_working_dir(PROJECT_B, "run cargo nextest in this repo");
    let direct = registration_pending(state);
    send_request(client, proxy_url, &direct, &body).await?;
    let managed = registered(state, PROJECT_A, project_id).await?;
    send_request(client, proxy_url, &managed, &body).await?;
    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    assert_eq!(received.len(), 2);
    let direct: Value = serde_json::from_slice(&received[0].body)?;
    assert_eq!(direct["messages"], body["messages"]);
    let forwarded: Value = serde_json::from_slice(&received[1].body)?;
    assert!(!forwarded.to_string().contains(LESSON_B));
    let text = last_block_text(&forwarded)?;
    assert!(
        text.contains(LESSON_A),
        "gate-4: the real project's lesson MUST appear in the forwarded body, got: {text}"
    );
    assert!(
        text.contains("<system-reminder source=\"proxy-lessons\">"),
        "forwarded body must carry the proxy-lessons reminder block, got: {text}"
    );
    Ok(project_id)
}

#[tokio::test]
async fn lessons_first_and_continued_requests_in_a_located_project_carry_them() -> anyhow::Result<()>
{
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ok_response())
        .mount(&mock)
        .await;

    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!(
            "MIKE_TEST_ADMIN_URL unset; skipping lessons_first_and_continued_requests_in_a_located_project_carry_them"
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

    let project = run_first_request_scenario(&state, &pool, &client, &proxy_url, &mock).await?;
    let located = Located {
        state: &state,
        pool: &pool,
        proxy_url: &proxy_url,
        project,
        root: PROJECT_A,
    };
    new_prompt_alone_is_matched_with_the_earlier_one(located, &client, &mock).await?;

    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
