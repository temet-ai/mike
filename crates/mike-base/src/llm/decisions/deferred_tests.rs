use std::collections::BTreeMap;

use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::point::{Decider, noul};
use super::record::{DecisionMode, DecisionSubject};
use crate::llm::OpenRouterClient;
use crate::settings::SettingsOverlay;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::acquire_ephemeral_db;

async fn answering(status: u16) -> MockServer {
    let server = MockServer::start().await;
    let body = json!({
        "model": "typesafe/jev-1.14",
        "answers": {"keep": {"type": "noul", "noul": 0.8}},
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    });
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

fn decider(
    server: &MockServer,
    persist: &PersistHandle,
    point: &'static str,
) -> anyhow::Result<Decider> {
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    Decider::with_mode(
        &client,
        persist,
        &SettingsOverlay::default(),
        point,
        DecisionMode::On,
    )
    .ok_or_else(|| anyhow::anyhow!("no decider"))
}

fn one_question() -> BTreeMap<String, super::Question> {
    BTreeMap::from([(
        "keep".to_owned(),
        noul("Does `text` say the build passed?", "yes", "no"),
    )])
}

#[tokio::test]
async fn ask_unrecorded_answers_and_record_writes_one_row_with_its_mark_and_ask_time()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let server = answering(200).await;
    let point = "deferred_test_answered";
    let decider = decider(&server, &persist, point)?;
    let before = chrono::Utc::now();
    let (asked, pending) = decider
        .ask_unrecorded(
            "set_v1",
            json!({"text": "The build passed."}),
            one_question(),
            DecisionSubject::default(),
            json!({}),
        )
        .await;
    assert_eq!(asked.noul("keep"), Some(0.8));
    assert_eq!(
        asked.record_id, None,
        "no row is written before the answer is returned"
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM decisions.records WHERE point = $1")
        .bind(point)
        .fetch_one(persist.pool())
        .await?;
    assert_eq!(rows, 0);

    let mut pending =
        pending.ok_or_else(|| anyhow::anyhow!("an answered call has a record to write"))?;
    pending.subject_mut().request_id = Some(42);
    let id = pending
        .record(json!({"verdict": "kept"}), "sent")
        .await
        .ok_or_else(|| anyhow::anyhow!("the record was not written"))?;

    let (outcome, applied, composed, request_id, created_at): (String, String, Value, Option<i64>, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as(
            "SELECT outcome, applied, composed, request_id, created_at FROM decisions.records WHERE id = $1",
        )
        .bind(id)
        .fetch_one(persist.pool())
        .await?;
    assert_eq!((outcome.as_str(), applied.as_str()), ("ok", "sent"));
    assert_eq!(composed, json!({"verdict": "kept"}));
    assert_eq!(request_id, Some(42));
    assert!(
        created_at >= before - chrono::Duration::seconds(1) && created_at <= chrono::Utc::now()
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM decisions.records WHERE point = $1")
        .bind(point)
        .fetch_one(persist.pool())
        .await?;
    assert_eq!(rows, 1);
    persist.pool().close().await;
    db.cleanup().await
}

#[tokio::test]
async fn ask_unrecorded_failed_call_records_the_failure_as_fail_open() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = PersistHandle::connect(&db.database_url).await?;
    let server = answering(500).await;
    let point = "deferred_test_failed";
    let decider = decider(&server, &persist, point)?;
    let (asked, pending) = decider
        .ask_unrecorded(
            "set_v1",
            json!({"text": "x"}),
            one_question(),
            DecisionSubject::default(),
            json!({}),
        )
        .await;
    assert!(asked.failed());
    let pending = pending.ok_or_else(|| anyhow::anyhow!("a failed call is still recorded"))?;
    let id = pending
        .record(json!({"score": 0.0}), "none")
        .await
        .ok_or_else(|| anyhow::anyhow!("the record was not written"))?;
    let (outcome, fail_open): (String, Option<bool>) =
        sqlx::query_as("SELECT outcome, fail_open FROM decisions.records WHERE id = $1")
            .bind(id)
            .fetch_one(persist.pool())
            .await?;
    assert_eq!((outcome.as_str(), fail_open), ("http_error", Some(true)));
    persist.pool().close().await;
    db.cleanup().await
}
