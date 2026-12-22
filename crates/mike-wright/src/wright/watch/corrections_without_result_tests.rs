use serde_json::Value;
use uuid::Uuid;

use super::fixtures_tests::Db;
use crate::store::persistence::test_support;

const CHECK: &str = "corrections_without_result";

async fn stored(db: &Db) -> anyhow::Result<(String, String, Value)> {
    Ok(
        sqlx::query_as("SELECT cadence, query, params FROM wright.checks WHERE name = $1")
            .bind(CHECK)
            .fetch_one(db.handle.pool())
            .await?,
    )
}

#[tokio::test]
async fn corrections_without_result_runs_on_the_daily_pass() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let (cadence, _, _) = stored(&db).await?;
    assert_eq!(cadence, "daily");
    assert!(db.findings(CHECK).await?.is_empty());
    db.cleanup().await
}

#[tokio::test]
async fn corrections_without_result_evaluates_reached_lessons_once() -> anyhow::Result<()> {
    let db = Db::boot().await?;
    let (_, query, params) = stored(&db).await?;
    // mike-keep: rust-sql-from-string the text is the check's own query from wright.checks, which the watch probe runs the same way (bounded.rs); the test explains that stored text, so it cannot be a literal
    let plan: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN {query}")))
        .bind(params)
        .fetch_all(db.handle.pool())
        .await?;
    assert!(
        plan.iter().any(|line| line.trim_start() == "CTE reached"),
        "reached is not materialised:\n{}",
        plan.join("\n")
    );
    db.cleanup().await
}

async fn settled_correction(db: &Db) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    let session_id = db.session(session, "1 minute").await?;
    test_support::seed_session_turns(db.handle.pool(), &session.to_string(), db.project, 1).await?;
    let correcting = db.request(session_id, "3 days", "primary").await?;
    sqlx::query("UPDATE requests.requests SET author_kind_id = 1 WHERE id = $1")
        .bind(correcting)
        .execute(db.handle.pool())
        .await?;
    sqlx::query(
        "INSERT INTO prompt_kinds.classifications (request_id, session_id, kind_id)
         SELECT $1, $2, k.id FROM prompt_kinds.kinds k WHERE k.code = 'operator'",
    )
    .bind(correcting)
    .bind(session_id)
    .execute(db.handle.pool())
    .await?;
    sqlx::query(
        "INSERT INTO memory.turn_facts (
             operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
             prompt_kind_at_close, next_state, next_genuine_request_id, next_state_at_close,
             next_genuine_request_id_at_close, text_chars, text_cut_at, aborted, interrupted,
             close_cause, ended_on, ended_on_version)
         SELECT t.id, t.session_id, 'test', now(), t.start_request_id, 'genuine', 'genuine',
                'resolved', $2, 'resolved', $2, 0, 0, false, false, 'next_prompt', 'other', 'test'
           FROM memory.operator_turns t WHERE t.session_id = $1",
    )
    .bind(session_id)
    .bind(correcting)
    .execute(db.handle.pool())
    .await?;
    sqlx::query(
        "WITH verdict AS (
             INSERT INTO memory.turn_verdicts (
                 operator_turn_id, session_id, mode, rubric_version, input_builder_version, model,
                 reaction, delivery, confidence, rationale, unmet_ask, evidence_quality, as_of,
                 input_text, projected, next_genuine_request_id, created_at)
             SELECT t.id, t.session_id, 'live', 'test', 'test', 'test', 'corrected', 'delivered',
                    0.9, 'skipped a step', 'run the tests', 'verified', now(), 'input', true, $2,
                    now() - interval '3 days'
               FROM memory.operator_turns t WHERE t.session_id = $1
             RETURNING id, operator_turn_id)
         UPDATE memory.operator_turns t SET live_verdict_id = v.id
           FROM verdict v WHERE t.id = v.operator_turn_id",
    )
    .bind(session_id)
    .bind(correcting)
    .execute(db.handle.pool())
    .await?;
    Ok(session)
}

async fn never_looked_at(db: &Db) -> anyhow::Result<Vec<Value>> {
    Ok(db
        .findings(CHECK)
        .await?
        .into_iter()
        .filter(|finding| finding.resource == "corrections the lesson proposer never looked at")
        .map(|finding| finding.evidence["corrections"].clone())
        .collect())
}

#[tokio::test]
async fn corrections_without_result_session_without_a_project_is_not_counted() -> anyhow::Result<()>
{
    let db = Db::boot().await?;
    sqlx::query(
        "UPDATE wright.checks SET params = jsonb_set(params, '{min_lessons}', '1') WHERE name = $1",
    )
    .bind(CHECK)
    .execute(db.handle.pool())
    .await?;
    let session = settled_correction(&db).await?;
    assert_eq!(never_looked_at(&db).await?, vec![Value::from(1)]);

    db.handle
        .assign_session_project(session, "(no project)")
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    assert_eq!(never_looked_at(&db).await?, Vec::<Value>::new());
    db.cleanup().await
}
