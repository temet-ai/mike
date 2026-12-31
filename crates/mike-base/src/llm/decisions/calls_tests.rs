use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use super::CallsOf;
use crate::llm::decisions::record::{
    CallResult, DecisionContext, DecisionMode, DecisionSubject, RecordInsert,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_captured_request, seed_project,
};

const POINT: &str = "directive";

async fn call(
    persist: &PersistHandle,
    mode: DecisionMode,
    session: Option<i64>,
    at: DateTime<Utc>,
) -> anyhow::Result<i64> {
    let mut context = DecisionContext::new(POINT, mode, "directive_v1");
    context.subject = DecisionSubject {
        session_id: session,
        ..DecisionSubject::default()
    };
    let result = CallResult {
        outcome: "ok",
        answers: Some(json!({"unit_0": {"type": "noul", "noul": 0.8}})),
        ..CallResult::default()
    };
    let record = RecordInsert {
        context: &context,
        model_requested: "local/large-1",
        state: &json!({"turn": "said"}),
        questions: &json!({"unit_0": {"type": "noul", "instructions": "Is it?"}}),
        request_body: &json!({"state": "said twice"}),
        result: &result,
        created_at: Some(at),
    };
    let store = crate::llm::decisions::store(persist);
    Ok(store.insert_decision_record(record).await?)
}

#[tokio::test]
async fn the_newest_live_calls_come_and_those_asked_for_and_none_of_a_session_left_out()
-> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = persist.pool();
    let project = seed_project(pool, "/work/calls").await?;
    seed_captured_request(pool, &Uuid::new_v4().to_string(), project, "primary", b"{}").await?;
    let session: i64 = sqlx::query_scalar("SELECT max(id) FROM sessions.sessions")
        .fetch_one(pool)
        .await?;
    let (now, on, known) = (Utc::now(), DecisionMode::On, Some(session));
    let long_ago = call(&persist, on, known, now - Duration::days(40)).await?;
    let taught = call(&persist, on, known, now - Duration::days(30)).await?;
    let older = call(&persist, on, known, now - Duration::hours(3)).await?;
    let newer = call(&persist, on, known, now - Duration::hours(2)).await?;
    let newest = call(&persist, on, known, now - Duration::hours(1)).await?;
    call(&persist, DecisionMode::Replay, known, now).await?;

    let store = crate::llm::decisions::store(&persist);
    let and_these = [taught];
    let of = CallsOf {
        since: now - Duration::days(14),
        newest_of_each_point: 2,
        and_these: &and_these,
    };
    let calls = store.calls_with_text(&of).await?;
    let ids: Vec<i64> = calls.rows.iter().filter_map(|c| c["id"].as_i64()).collect();
    assert_eq!((ids, calls.left_out), (vec![taught, newer, newest], 0));
    assert!(long_ago < taught && taught < older);
    let first = &calls.rows[0];
    assert_eq!(first["state"], json!({"turn": "said"}));
    assert_eq!(first["question_set"], "directive_v1");
    let asked_at = first["asked_at"].as_f64().unwrap_or_default();
    let days_ago = (now.timestamp() as f64 - asked_at) / 86_400.0;
    assert!((29.9..30.1).contains(&days_ago), "{days_ago}");
    assert_eq!(first["answers"]["unit_0"]["noul"], 0.8);
    assert_eq!(first.get("request_body"), None::<&Value>);

    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('calls', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, 7, 'probe_prompt', batch.id FROM batch",
    )
    .bind(session)
    .execute(pool)
    .await?;
    let none = store.calls_with_text(&of).await?;
    assert_eq!((none.rows.len(), none.left_out), (0, 3));
    persist.pool().close().await;
    db.cleanup().await
}
