use std::collections::HashMap;

use chrono::{TimeDelta, Utc};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use super::actor_work::ActorProgress;
use super::db_test_support::isolated;
use crate::store::persistence::test_support::seed_project;

async fn session(pool: &PgPool, project: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(project)
    .fetch_one(pool)
    .await?)
}

async fn decision(pool: &PgPool, session: i64, actor: &str, item: i64) -> anyhow::Result<()> {
    let generation = Uuid::new_v4().to_string();
    sqlx::query(
        "WITH called AS (
             INSERT INTO llm.calls (role, model, outcome, session_id, actor, generation_id, cost_usd)
             VALUES ('decision', 'test/model', 'ok', $1, $2, $3, 0.5)
         )
         INSERT INTO decisions.records
                (point, mode, question_set, question_set_hash, model_requested, state, questions,
                 request_body, outcome, session_id, generation_id, composed)
         VALUES ('supply_verdict', 'on', 'v4', 'hash', 'test/model', '{\"turn\": 1}', '{\"used\": {}}',
                 jsonb_build_object('nonce', $3::text), 'ok', $1, $3, $4)",
    )
    .bind(session)
    .bind(actor)
    .bind(generation)
    .bind(json!({"verdict": {"item_id": item}}))
    .execute(pool)
    .await?;
    Ok(())
}

async fn votes(pool: &PgPool, session: i64, times: i32, outcome: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO llm.calls (role, model, outcome, session_id, actor, request_body)
         SELECT 'steerer', 'test/model', $3, $1, 'fleet_steerer', '{\"ask\": \"block?\"}'
           FROM generate_series(1, $2)",
    )
    .bind(session)
    .bind(times)
    .bind(outcome)
    .execute(pool)
    .await?;
    Ok(())
}

async fn finished_input(
    pool: &PgPool,
    session: i64,
    source: i64,
    secs: i32,
    result: &str,
    receipt: Option<i64>,
) -> anyhow::Result<()> {
    sqlx::query(
        "SELECT state.queue_session_input($1, 'turn_judge', 'closed', $2, NULL, NULL, now())",
    )
    .bind(session)
    .bind(source)
    .execute(pool)
    .await?;
    sqlx::query(
        "UPDATE state.session_inputs
            SET changed_at = now() - make_interval(secs => $2), completed_at = now(), result = $3,
                result_id = $4
          WHERE source_id = $1",
    )
    .bind(source)
    .bind(f64::from(secs))
    .bind(result)
    .bind(receipt)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn actor_progress_counts_repeats_and_votes() -> anyhow::Result<()> {
    let (db, persist) = isolated().await?;
    let pool = persist.pool();
    let project = seed_project(pool, "/srv/actor-progress").await?;
    let first = session(pool, project).await?;
    let second = session(pool, project).await?;
    for item in [7, 7, 7, 8] {
        decision(pool, first, "supply_verdict", item).await?;
    }
    decision(pool, second, "supply_verdict", 7).await?;
    decision(pool, first, "supply_verdict_history", 7).await?;
    votes(pool, first, 3, "ok").await?;
    votes(pool, second, 4, "ok").await?;
    votes(pool, second, 1, "refused_rate").await?;
    finished_input(pool, first, 1, 100, "verdict", Some(11)).await?;
    finished_input(pool, first, 2, 9_000, "superseded", None).await?;
    finished_input(pool, first, 3, 9_000, "policy_skip", None).await?;

    finished_input(pool, second, 4, 9_000, "policy_skip", None).await?;
    sqlx::query("UPDATE state.session_inputs SET failures = 8 WHERE source_id = 4")
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO llm.call_admissions (attempt_uuid, limiter_scope, role, provider, actor)
         VALUES ($1, 'global', 'side_call', 'openrouter', 'thread_pick')",
    )
    .bind(Uuid::new_v4())
    .execute(pool)
    .await?;

    let now = Utc::now();
    let progress: HashMap<String, ActorProgress> = persist
        .read_actor_progress(now - TimeDelta::hours(1), now + TimeDelta::minutes(5))
        .await?
        .into_iter()
        .map(|row| (row.actor.clone(), row))
        .collect();
    let of = |actor: &str| progress.get(actor).cloned().unwrap_or_default();

    let live = of("supply_verdict");
    assert_eq!((live.calls, live.repeated_calls), (5, 2));
    assert_eq!(live.cost_usd, Some(2.5));
    let history = of("supply_verdict_history");
    assert_eq!((history.calls, history.repeated_calls), (1, 0));

    let steerer = of("fleet_steerer");
    assert_eq!(
        (steerer.calls, steerer.refused_calls, steerer.repeated_calls),
        (7, 1, 1)
    );
    assert_eq!(steerer.calls_without_price, 7);

    let judge = of("turn_judge");
    assert_eq!((judge.completed, judge.useful), (Some(4), Some(1)));
    for secs in [judge.p50_secs, judge.p95_secs, judge.p99_secs] {
        assert!(
            secs.is_some_and(|secs| (secs - 100.0).abs() < 5.0),
            "{secs:?}"
        );
    }
    let picks = of("thread_pick");
    assert_eq!((picks.calls, picks.calls_without_price), (1, 1));

    let earlier = persist
        .read_actor_progress(now - TimeDelta::hours(2), now - TimeDelta::hours(1))
        .await?;
    assert_eq!(earlier, []);

    let work = persist.read_actor_work().await?;
    let names: Vec<&str> = work.iter().map(|row| row.actor.as_str()).collect();
    assert_eq!(names.len(), 15, "{names:?}");
    assert_eq!(names.first(), Some(&"turn_judge"));
    let row = |actor: &str| work.iter().find(|row| row.actor == actor);
    assert_eq!(row("steering_delivery").map(|row| row.ready), Some(Some(0)));
    assert_eq!(row("supply_verdict").map(|row| row.ready), Some(None));
    let given_up = row("turn_judge").cloned().unwrap_or_default();
    assert_eq!(
        (given_up.failed, given_up.most_attempts),
        (Some(1), Some(8))
    );
    assert_eq!(given_up.problems, ["keeps_failing"]);
    db.cleanup().await
}
