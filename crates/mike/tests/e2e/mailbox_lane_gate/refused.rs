use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use crate::test_db::TestDb;

use super::support::{
    boot_proxy, mailbox_redelivery_state, mailbox_row_state, ok_response, primary_body,
    queue_mailbox_message, send_request, wait_for_session_row,
};

const MAIL: &str = "the build is red since noon";

fn refusing_the_second() -> impl Fn(&Request) -> ResponseTemplate {
    let seen = AtomicUsize::new(0);
    move |_| {
        if seen.fetch_add(1, Ordering::SeqCst) == 1 {
            ResponseTemplate::new(529).set_body_json(json!({
                "type": "error",
                "error": {"type": "overloaded_error", "message": "Overloaded"}
            }))
        } else {
            ok_response()
        }
    }
}

#[tokio::test]
async fn mail_on_a_refused_request_is_delivered_with_the_next_prompt() -> anyhow::Result<()> {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(refusing_the_second())
        .mount(&mock)
        .await;
    let Some(factory) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping mail_on_a_refused_request");
        return Ok(());
    };
    let db = factory.acquire_isolated().await?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .connect(&db.database_url)
        .await?;
    let (_state, proxy, inspect, shutdown) = boot_proxy(&mock.uri(), &db.database_url).await?;
    let client = reqwest::Client::new();
    let session = uuid::Uuid::new_v4();
    let id = session.to_string();
    send_request(&client, &proxy, &id, &primary_body("init")).await?;
    wait_for_session_row(&pool, session).await?;
    let mail = queue_mailbox_message(&client, &inspect, &pool, session, MAIL).await?;

    let refused = send_request(&client, &proxy, &id, &primary_body("first turn")).await;
    let after_refusal = mailbox_redelivery_state(&pool, mail).await?;
    for turn in ["second turn", "third turn"] {
        send_request(&client, &proxy, &id, &primary_body(turn)).await?;
    }

    assert!(refused.is_err());
    assert_eq!(after_refusal, (0, false, false), "a refusal is no delivery");
    let copies: Vec<usize> = mock
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| String::from_utf8_lossy(&request.body).matches(MAIL).count())
        .collect();
    assert_eq!(copies, vec![0, 1, 1, 0]);
    assert_eq!(mailbox_row_state(&pool, mail).await?, (true, true));

    shutdown.cancel();
    pool.close().await;
    db.cleanup().await?;
    Ok(())
}
