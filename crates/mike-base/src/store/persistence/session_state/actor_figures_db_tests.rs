use std::collections::BTreeMap;

use serde_json::json;
use sqlx::PgPool;

use super::super::kind_rows::set_kind;
use super::super::test_rows::session;
use super::actor_views_db_tests::seed_calls;
use crate::llm::decisions::record::{CallResult, DecisionContext, DecisionMode, RecordInsert};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::test_support::seed_session_turns;

async fn figures(pool: &PgPool) -> anyhow::Result<BTreeMap<String, i64>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT measure, value
           FROM state.session_actor_figures(now() - interval '1 day', now() + interval '1 minute')",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

async fn role_call(
    pool: &PgPool,
    session_id: Option<i64>,
    role: &str,
    actor: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor)
         VALUES ($2, 'test/model', 'ok', $1, $3)",
    )
    .bind(session_id)
    .bind(role)
    .bind(actor)
    .execute(pool)
    .await?;
    Ok(())
}

async fn lesson_question(handle: &PersistHandle, session_id: i64) -> anyhow::Result<()> {
    let mut context = DecisionContext::new("lesson_supply", DecisionMode::On, "lesson_supply_v1");
    context.subject.session_id = Some(session_id);
    let questions = json!({"lesson_41": {"type": "noul"}});
    let result = CallResult {
        outcome: "ok",
        ..CallResult::default()
    };
    crate::llm::decisions::store(handle)
        .insert_decision_record(RecordInsert {
            context: &context,
            model_requested: "typesafe/jev-1.14",
            state: &json!({}),
            questions: &questions,
            request_body: &json!({}),
            result: &result,
            created_at: None,
        })
        .await?;
    Ok(())
}

async fn quiet_session_with_old_request(fx: &Fixture) -> anyhow::Result<i64> {
    let uuid = uuid::Uuid::new_v4();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind,
                                        kind_rule)
         VALUES ($1, $2, now() - interval '31 hours', now() - interval '30 hours', 'interactive',
                 'launch_plain')
         RETURNING id",
    )
    .bind(uuid)
    .bind(fx.sentinel)
    .fetch_one(fx.handle.pool())
    .await?;
    seed_session_turns(fx.handle.pool(), &uuid.to_string(), fx.sentinel, 1).await?;
    sqlx::query("UPDATE requests.requests SET created_at = now() - interval '30 hours' WHERE session_id = $1")
        .bind(id)
        .execute(fx.handle.pool())
        .await?;
    Ok(id)
}

async fn judged_twice(pool: &PgPool, session_id: i64) -> anyhow::Result<()> {
    let bundle: i64 = sqlx::query_scalar(
        "INSERT INTO eval.bundles (role, origin, status, components, content_sha256, build_sha)
         VALUES ('turn_judge', 'candidate', 'candidate', '{}'::jsonb, 'x', 'test') RETURNING id",
    )
    .fetch_one(pool)
    .await?;
    sqlx::query(
        "INSERT INTO memory.turn_verdicts
                (operator_turn_id, session_id, mode, bundle_id, rubric_version,
                 input_builder_version, model, reaction, delivery, confidence, rationale,
                 unmet_ask, evidence_quality, projected, as_of, input_text)
         SELECT t.id, t.session_id, 'live', $2, 'test', 'test', 'test', 'accepted', 'none', 0.9,
                'r', '', 'absent', true, now(), 'input'
           FROM memory.operator_turns t, generate_series(1, 2)
          WHERE t.session_id = $1",
    )
    .bind(session_id)
    .bind(bundle)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn state_session_actor_figures_counts_each_measure() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let print = session(pool, fx.sentinel, 60).await?;
    set_kind(pool, print, "print", "path").await?;
    for _ in 0..3 {
        role_call(pool, Some(print), "session_judge", None).await?;
    }
    let quiet = quiet_session_with_old_request(&fx).await?;
    role_call(pool, Some(quiet), "judge_worker", None).await?;
    judged_twice(pool, quiet).await?;
    let asked = session(pool, fx.sentinel, 60).await?;
    lesson_question(&fx.handle, asked).await?;
    lesson_question(&fx.handle, asked).await?;
    role_call(pool, None, "steerer", Some("fleet_steerer")).await?;
    seed_calls(pool, asked, 2, "refused_session_cap").await?;

    let got = figures(pool).await?;
    assert_eq!(got.get("calls_on_unattended_kinds"), Some(&3), "{got:?}");
    assert_eq!(got.get("calls_after_quiet_day"), Some(&1), "{got:?}");
    assert_eq!(got.get("turns_judged_twice"), Some(&1), "{got:?}");
    assert_eq!(
        got.get("lesson_questions_repeated_in_context"),
        Some(&1),
        "{got:?}"
    );
    assert_eq!(
        got.get("session_calls_without_session"),
        Some(&1),
        "{got:?}"
    );
    assert_eq!(got.get("max_calls_one_session_24h"), Some(&3), "{got:?}");
    assert_eq!(got.get("daily_call_cap"), Some(&500), "{got:?}");
    fx.db.cleanup().await
}

async fn quiet_day_verdict(
    handle: &PersistHandle,
    session_id: i64,
    actor: &str,
) -> anyhow::Result<()> {
    let mut context = DecisionContext::new("supply_verdict", DecisionMode::On, "supply_verdict_v1");
    context.subject.session_id = Some(session_id);
    let result = CallResult {
        outcome: "ok",
        generation_id: Some(format!("gen-{actor}")),
        ..CallResult::default()
    };
    crate::llm::decisions::store(handle)
        .insert_decision_record(RecordInsert {
            context: &context,
            model_requested: "typesafe/jev-1.14",
            state: &json!({}),
            questions: &json!({}),
            request_body: &json!({}),
            result: &result,
            created_at: None,
        })
        .await?;
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, generation_id)
         VALUES ('decision', 'test/model', 'ok', $1, $2, $3)",
    )
    .bind(session_id)
    .bind(actor)
    .bind(format!("gen-{actor}"))
    .execute(handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn quiet_day_figure_leaves_out_supply_verdicts_and_unattended_only_historical_ones()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let quiet = quiet_session_with_old_request(&fx).await?;
    set_kind(pool, quiet, "print", "path").await?;
    quiet_day_verdict(&fx.handle, quiet, "supply_verdict").await?;
    quiet_day_verdict(&fx.handle, quiet, "supply_verdict_history").await?;

    let got = figures(pool).await?;
    assert_eq!(got.get("calls_after_quiet_day"), Some(&0), "{got:?}");
    assert_eq!(got.get("calls_on_unattended_kinds"), Some(&1), "{got:?}");
    fx.db.cleanup().await
}
