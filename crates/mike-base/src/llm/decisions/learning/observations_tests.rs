use serde_json::{Value, json};
use sqlx::PgPool;

use super::super::{NewExample, text_world::World, upsert_examples};
use super::{SOURCE, sync};
use crate::store::persistence::test_support::seed::seed_session_turns;

const SUBJECT: &str = "
WITH cited AS (
    UPDATE memory.operator_turns SET user_prompt = 'please check', opened_by = 'operator',
           final_assistant_text = 'Checked it.'
     WHERE session_id = $1
    RETURNING id, session_id, project_id
), asked AS (
    INSERT INTO decisions.opportunities
        (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until,
         session_id, project_id, operator_turn_id, mode, origin)
    SELECT gen_random_uuid(), 'turn_judge', 'turn_judge_stop_v1', 'case', 'family', 'eligible',
           now(), now(), session_id, project_id, id, 'on', 'live' FROM cited
    RETURNING id, operator_turn_id
), actual AS (
    INSERT INTO decisions.attempts
           (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
    SELECT gen_random_uuid(), id, 'active', 'fresh', 'answered', 'local/test', 'test', now()
      FROM asked
), facts AS (
    INSERT INTO memory.turn_facts
           (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
            prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
            interrupted, close_cause, ended_on, ended_on_version)
    SELECT id, session_id, 'test', now(), id, 'genuine', 'genuine', 'pending', 'pending', 0, 0,
           false, false, 'next_prompt', 'report', 'test'
      FROM cited
), saved AS (
    INSERT INTO decisions.snapshots(opportunity_id, state_hash, features)
    SELECT id, 'snapshot', '{\"delivery\":{\"before\":1}}' FROM asked
), item AS (
    INSERT INTO decisions.items
        (opportunity_id, question_key, axis, item_key, position, target_type, options)
    SELECT id, 'delivery', 'delivery', 'asked', 0, 'choice', '[\"delivered\",\"partial\"]'
      FROM asked
    RETURNING id
)
SELECT item.id, asked.operator_turn_id FROM item, asked";

async fn subject(pool: &PgPool, session: i64) -> anyhow::Result<(i64, i64)> {
    let (uuid, project): (String, i64) =
        sqlx::query_as("SELECT session_uuid::text, project_id FROM sessions.sessions WHERE id=$1")
            .bind(session)
            .fetch_one(pool)
            .await?;
    seed_session_turns(pool, &uuid, project, 1).await?;
    Ok(sqlx::query_as(SUBJECT)
        .bind(session)
        .fetch_one(pool)
        .await?)
}

async fn record(pool: &PgPool, owner: i64, observations: Value) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO workspace.session_notes(session_id, kind, status, tags, title, data)
         VALUES ($1, 'decision_observations', 'done', ARRAY['decision-evidence'], 'review', $2)
         RETURNING id",
    )
    .bind(owner)
    .bind(json!({"version":1, "question":"What was delivered?", "observations":observations}))
    .fetch_one(pool)
    .await?)
}

async fn current(pool: &PgPool) -> anyhow::Result<Vec<(String, Value, bool)>> {
    Ok(sqlx::query_as(
        "SELECT target, features, decisions.learning_example_stands(id)
           FROM decisions.learning_evidence
          WHERE source = $1 AND role='fit' AND NOT whole_point AND ask IS NULL
            AND writer='session' AND session_id IS NOT NULL AND available_at >= decided_at",
    )
    .bind(SOURCE)
    .fetch_all(pool)
    .await?)
}

#[tokio::test]
async fn cited_observations_use_original_inputs_and_yield_to_receipts() -> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let pool = world.persist.pool();
    let who = world.sessions[1];
    let (item, turn) = subject(pool, world.sessions[0]).await?;
    let (_, wrong) = subject_of_another_session(pool, world.sessions[2]).await?;
    let cite = |id, answer: &str| {
        json!({
            "item_id":item,"turn_id":id,"target":answer,"basis":"prompt",
            "reason":"named request", "facts":{"before":-1}
        })
    };
    record(pool, who, json!([cite(turn, "outside")])).await?;
    record(pool, who, json!([cite(wrong, "partial")])).await?;
    record(
        pool,
        who,
        json!([{"item_id":"abc","turn_id":{},"target":null}]),
    )
    .await?;
    record(pool, who, json!({})).await?;
    assert_eq!(sync(&world.persist).await?.added, 0);
    let note = record(pool, who, json!([cite(turn, "delivered")])).await?;
    assert_eq!(sync(&world.persist).await?.added, 1);
    assert_eq!(sync(&world.persist).await?.unchanged, 1);
    assert_eq!(
        current(pool).await?,
        [("delivered".to_owned(), json!({"before":1}), true)]
    );
    let other = record(pool, who, json!([cite(turn, "partial")])).await?;
    assert_eq!(sync(&world.persist).await?.withdrawn, 1);
    assert!(current(pool).await?.is_empty());
    sqlx::query("UPDATE workspace.session_notes SET status='cancelled' WHERE id=$1")
        .bind(other)
        .execute(pool)
        .await?;
    assert_eq!(sync(&world.persist).await?.revised, 1);
    sqlx::query("UPDATE workspace.session_notes SET data=jsonb_set(data, '{observations,0,target}', '\"partial\"') WHERE id=$1")
        .bind(note).execute(pool).await?;
    assert!(!current(pool).await?[0].2);
    assert_eq!(sync(&world.persist).await?.revised, 1);
    assert_eq!(current(pool).await?[0].0, "partial");
    sqlx::query("UPDATE memory.operator_turns SET user_prompt='a different question' WHERE id=$1")
        .bind(turn)
        .execute(pool)
        .await?;
    assert_eq!(sync(&world.persist).await?.withdrawn, 1);
    assert_eq!(sync(&world.persist).await?.written(), 0);
    sqlx::query("DELETE FROM workspace.session_notes WHERE id=$1")
        .bind(note)
        .execute(pool)
        .await?;
    let newer = record(pool, who, json!([cite(turn, "partial")])).await?;
    assert_eq!(sync(&world.persist).await?.revised, 1);
    sqlx::query("DELETE FROM workspace.session_notes WHERE id=$1")
        .bind(newer)
        .execute(pool)
        .await?;
    assert_eq!(sync(&world.persist).await?.withdrawn, 1);
    record(pool, who, json!([cite(turn, "partial")])).await?;
    assert_eq!(sync(&world.persist).await?.revised, 1);
    world.exclude(world.sessions[0]).await?;
    assert_eq!(sync(&world.persist).await?.withdrawn, 1);
    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at=now() WHERE session_id=$1")
        .bind(world.sessions[0])
        .execute(pool)
        .await?;
    assert_eq!(sync(&world.persist).await?.revised, 1);
    stronger_evidence(&world).await?;
    assert_eq!(sync(&world.persist).await?.withdrawn, 1);
    assert!(current(pool).await?.is_empty());
    world.close().await
}

async fn subject_of_another_session(pool: &PgPool, session: i64) -> anyhow::Result<(i64, i64)> {
    let (uuid, project): (String, i64) =
        sqlx::query_as("SELECT session_uuid::text, project_id FROM sessions.sessions WHERE id=$1")
            .bind(session)
            .fetch_one(pool)
            .await?;
    seed_session_turns(pool, &uuid, project, 1).await?;
    Ok(sqlx::query_as(
        "UPDATE memory.operator_turns SET user_prompt='also check', opened_by='operator'
                        WHERE session_id=$1 RETURNING session_id, id",
    )
    .bind(session)
    .fetch_one(pool)
    .await?)
}

async fn stronger_evidence(world: &World) -> anyhow::Result<()> {
    let row = NewExample {
        point: "turn_judge".into(),
        variant: "turn_judge_stop_v1".into(),
        axis: "delivery".into(),
        source: "turn_asked_act_v1".into(),
        target: "delivered".into(),
        writer: "code".into(),
        ..super::super::text_world::example("asked", world.sessions[0], chrono::Utc::now())
    };
    assert_eq!(upsert_examples(&world.persist, &[row]).await?.added, 1);
    Ok(())
}
