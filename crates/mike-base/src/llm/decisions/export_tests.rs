use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::llm::decisions::record::{
    CallResult, DecisionContext, DecisionMode, DecisionSubject, RecordInsert,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{
    acquire_ephemeral_db, seed_captured_request, seed_project,
};

const POINT: &str = "directive";
const MAY_QUOTE_OTHERS: &str = "criteria_contract";
const SAID: &str = "the plan nobody may read";

async fn record(
    persist: &PersistHandle,
    mode: DecisionMode,
    session: Option<i64>,
) -> anyhow::Result<i64> {
    record_of(persist, POINT, mode, session).await
}

async fn record_of(
    persist: &PersistHandle,
    point: &'static str,
    mode: DecisionMode,
    session: Option<i64>,
) -> anyhow::Result<i64> {
    let mut context = DecisionContext::new(point, mode, "directive_v1");
    context.subject = DecisionSubject {
        session_id: session,
        ..DecisionSubject::default()
    };
    let result = CallResult {
        outcome: "schema_error",
        error: Some(format!("refused: {SAID}")),
        response_raw: Some(SAID.to_owned()),
        answers: Some(json!({"unit_0": {"type": "choice", "choice": "forbids"}})),
        ..CallResult::default()
    };
    let store = crate::llm::decisions::store(persist);
    let id = store
        .insert_decision_record(RecordInsert {
            context: &context,
            model_requested: "small-1",
            state: &json!({"turn": SAID}),
            questions: &json!({"unit_0": {"type": "choice", "instructions": SAID}}),
            request_body: &json!({"state": SAID}),
            result: &result,
            created_at: None,
        })
        .await?;
    sqlx::query("UPDATE decisions.records SET composed = $2 WHERE id = $1")
        .bind(id)
        .bind(json!({"verdict": {"score": 0.8, "quote": SAID}}))
        .execute(persist.pool())
        .await?;
    store
        .insert_decision_outcome(id, "right", "claude_review", &json!({"why": SAID}))
        .await?;
    Ok(id)
}

fn all(with_text: bool) -> ExportOf<'static> {
    ExportOf {
        point: Some(POINT),
        with_outcomes: true,
        with_text,
        ..ExportOf::default()
    }
}

#[tokio::test]
async fn an_export_has_no_text_by_default_and_nothing_of_a_session_left_out() -> anyhow::Result<()>
{
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let pool = persist.pool();
    let project = seed_project(pool, "/work/export").await?;
    let uuid = Uuid::new_v4().to_string();
    seed_captured_request(pool, &uuid, project, "primary", b"{}").await?;
    let session: i64 = sqlx::query_scalar("SELECT max(id) FROM sessions.sessions")
        .fetch_one(pool)
        .await?;
    let known = record(&persist, DecisionMode::On, Some(session)).await?;
    record(&persist, DecisionMode::On, None).await?;
    record(&persist, DecisionMode::Replay, None).await?;

    let store = crate::llm::decisions::store(&persist);
    let plain = store.export_decisions(&all(false)).await?;
    assert_eq!((plain.rows.len(), plain.left_out), (1, 2));
    let row = &plain.rows[0];
    assert_eq!(row["id"], known);
    assert!(!row.to_string().contains(SAID), "{row}");
    assert_eq!(row["answers"]["unit_0"]["choice"], "forbids");
    assert_eq!(row["questions"], json!({"unit_0": {"type": "choice"}}));
    assert_eq!(row["composed"], json!({"verdict": {"score": 0.8}}));
    assert_eq!(row["outcomes"][0]["label"], "right");
    assert_eq!(row["outcomes"][0]["writer"], "claude");

    let with_text = store.export_decisions(&all(true)).await?;
    assert_eq!(with_text.rows[0]["state"]["turn"], SAID);
    let names = |row: &Value| -> Vec<String> {
        let names = row.as_object().map(|row| row.keys().cloned().collect());
        names.unwrap_or_default()
    };
    assert_eq!(names(row), names(&with_text.rows[0]), "the same fields");

    record_of(&persist, MAY_QUOTE_OTHERS, DecisionMode::On, Some(session)).await?;
    let of_others = |with_text| ExportOf {
        point: Some(MAY_QUOTE_OTHERS),
        ..all(with_text)
    };
    let numbers = store.export_decisions(&of_others(false)).await?;
    assert_eq!((numbers.rows.len(), numbers.left_out), (1, 0));
    assert!(!numbers.rows[0].to_string().contains(SAID));
    let text = store.export_decisions(&of_others(true)).await?;
    assert_eq!((text.rows.len(), text.left_out), (0, 1), "whose words?");

    let labelled: Vec<i64> =
        sqlx::query_scalar("SELECT record_id FROM decisions.labels WHERE point = $1 ORDER BY 1")
            .bind(POINT)
            .fetch_all(pool)
            .await?;
    assert_eq!(labelled, [known, known + 1], "no rate rests on an import");

    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('export', '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, 7, 'probe_prompt', batch.id FROM batch",
    )
    .bind(session)
    .execute(pool)
    .await?;
    for with_text in [false, true] {
        let none = store.export_decisions(&all(with_text)).await?;
        assert_eq!((none.rows.len(), none.left_out), (0, 3));
    }
    persist.pool().close().await;
    db.cleanup().await
}
