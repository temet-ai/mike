use crate::first_request_placement::registered;
use crate::test_db::TestDb;

use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer};

use super::support::{
    body_with_working_dir, boot_proxy, create_project, insert_lesson, locate_project_at,
    ok_response, send_request,
};

const PROJECT: &str = "/srv/work/continued-request-demo";
const LESSON: &str = "ALWAYS run make targets, never raw cargo nextest in this repo";
const EARLIER_PROMPT: &str = "run cargo nextest in this repo";
const LIVE_REQUEST_ID: i64 = 700_000;

fn continued(prompt: &str) -> Value {
    let mut body = body_with_working_dir(PROJECT, prompt);
    body["thread"] = json!({"type": "continue", "previous_message_id": "msg_lesson"});
    body
}

async fn forwarded(mock: &MockServer) -> anyhow::Result<Vec<String>> {
    let received = mock
        .received_requests()
        .await
        .ok_or_else(|| anyhow::anyhow!("wiremock recorded no requests"))?;
    received
        .iter()
        .map(|request| Ok(serde_json::from_slice::<Value>(&request.body)?["messages"].to_string()))
        .collect()
}

#[tokio::test]
async fn lessons_continued_request_with_only_the_new_prompt_matches_the_earlier_prompt()
-> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping the continued request test");
        return Ok(());
    };
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ok_response())
        .mount(&mock)
        .await;
    let db = factory.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db.database_url)
        .await?;
    sqlx::query("SELECT setval(pg_get_serial_sequence('requests.requests', 'id'), $1)")
        .bind(LIVE_REQUEST_ID)
        .execute(&pool)
        .await?;
    sqlx::query(
        "INSERT INTO config.settings (key, value) VALUES ('reminders.inject_lessons', 'true')
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
    )
    .execute(&pool)
    .await?;
    let (state, proxy_url, shutdown) = boot_proxy(&mock.uri(), &db.database_url).await?;
    let project = create_project(&pool, PROJECT).await?;
    locate_project_at(&state, project, PROJECT).await?;
    let session = registered(&state, PROJECT, project).await?;
    let client = reqwest::Client::new();

    let first = body_with_working_dir(PROJECT, EARLIER_PROMPT);
    send_request(&client, &proxy_url, &session, &first).await?;
    insert_lesson(&pool, project, "correction", LESSON, "daily").await?;
    mike::lesson_worker::refresh_lesson_cache(&state).await;
    let next = continued("yes, please do");
    send_request(&client, &proxy_url, &session, &next).await?;

    let sent = forwarded(&mock).await?;
    let with_lesson: Vec<bool> = sent.iter().map(|body| body.contains(LESSON)).collect();
    assert_eq!(with_lesson, [false, true], "{sent:#?}");
    assert!(!sent[1].contains(EARLIER_PROMPT), "{}", sent[1]);

    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
