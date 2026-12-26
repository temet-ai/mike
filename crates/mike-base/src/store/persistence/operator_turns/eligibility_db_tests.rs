use sqlx::PgPool;

use super::eligible_without_verdict;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::test_support::seed_session_turns;

async fn bundle(pool: &PgPool) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO eval.bundles (role, origin, status, components, content_sha256, build_sha)
         VALUES ('turn_judge', 'candidate', 'candidate', '{}'::jsonb, 'x', 'test') RETURNING id",
    )
    .fetch_one(pool)
    .await?)
}

async fn session_with_turn(pool: &PgPool, project: i64, kind: &str) -> anyhow::Result<i64> {
    let uuid = uuid::Uuid::new_v4();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind,
                                        kind_rule)
         VALUES ($1, $2, now() - interval '2 hours', now(), $3, 'launch_plain')
         RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .bind(kind)
    .fetch_one(pool)
    .await?;
    seed_session_turns(pool, &uuid.to_string(), project, 1).await?;
    sqlx::query(
        "INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id,
             prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
             text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
             ended_on_version)
         SELECT t.id, t.session_id, 'test', now(), t.start_request_id, 'genuine', 'genuine',
                'none_session_settled', 'none_session_settled', 0, 0, false, false,
                'next_prompt', 'none', 'test'
           FROM memory.operator_turns t
          WHERE t.session_id = $1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(id)
}

async fn claimable(pool: &PgPool, bundle: i64, session_id: i64) -> anyhow::Result<i64> {
    let sql = format!(
        "SELECT count(*) {} AND t.session_id = $2",
        eligible_without_verdict()
    );
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(bundle)
        .bind(session_id)
        .fetch_one(pool)
        .await?)
}

async fn replied(pool: &PgPool, session_id: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.turn_facts
            SET next_state = 'resolved', next_genuine_request_id = max_request_id
          WHERE session_id = $1",
    )
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

async fn judge(pool: &PgPool, bundle: i64, session_id: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.turn_verdicts
                (operator_turn_id, session_id, mode, bundle_id, rubric_version,
                 input_builder_version, model, reaction, delivery, confidence, rationale,
                 unmet_ask, evidence_quality, projected, as_of, input_text,
                 next_genuine_request_id)
         SELECT f.operator_turn_id, f.session_id, 'live', $2, 'test', 'test', 'test', 'accepted',
                'none', 0.9, 'r', '', 'absent', true, now(), 'input', f.next_genuine_request_id
           FROM memory.turn_facts f WHERE f.session_id = $1",
    )
    .bind(session_id)
    .bind(bundle)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn turn_judge_waits_for_reaction_and_judges_each_reply_once() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let b = bundle(pool).await?;
    let id = session_with_turn(pool, fx.sentinel, "interactive").await?;
    assert_eq!(
        claimable(pool, b, id).await?,
        0,
        "no reaction yet, session open"
    );
    replied(pool, id).await?;
    assert_eq!(claimable(pool, b, id).await?, 1, "the operator replied");
    judge(pool, b, id).await?;
    assert_eq!(claimable(pool, b, id).await?, 0, "judged once");
    let other = session_with_turn(pool, fx.sentinel, "interactive").await?;
    sqlx::query(
        "UPDATE memory.turn_facts f
            SET next_genuine_request_id = o.max_request_id
           FROM memory.turn_facts o
          WHERE f.session_id = $1 AND o.session_id = $2",
    )
    .bind(id)
    .bind(other)
    .execute(pool)
    .await?;
    assert_eq!(
        claimable(pool, b, id).await?,
        1,
        "the turn turned out to have another reply"
    );
    judge(pool, b, id).await?;
    assert_eq!(
        claimable(pool, b, id).await?,
        0,
        "judged once on that reply"
    );
    fx.db.cleanup().await
}

async fn turn_of(pool: &PgPool, session_id: i64) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT operator_turn_id FROM memory.turn_facts WHERE session_id = $1")
            .bind(session_id)
            .fetch_one(pool)
            .await?,
    )
}

async fn leave_out(pool: &PgPool, session_id: i64, turn: Option<i64>) -> anyhow::Result<()> {
    sqlx::query(
        "WITH batch AS (
             INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
             VALUES ('left out ' || gen_random_uuid(), '{}', '{}', 'test') RETURNING id)
         INSERT INTO eval.population_exclusions
                (session_id, operator_turn_id, reason, import_batch_id)
         SELECT $1, $2, 'scratch_project', id FROM batch",
    )
    .bind(session_id)
    .bind(turn)
    .execute(pool)
    .await?;
    Ok(())
}

async fn take_back_in(pool: &PgPool, session_id: i64) -> anyhow::Result<()> {
    sqlx::query("UPDATE eval.population_exclusions SET withdrawn_at = now() WHERE session_id = $1")
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

#[tokio::test]
async fn turn_judge_skips_a_left_out_turn_and_one_whose_reply_is_left_out() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let b = bundle(pool).await?;
    let id = session_with_turn(pool, fx.sentinel, "interactive").await?;
    replied(pool, id).await?;
    let other = session_with_turn(pool, fx.sentinel, "interactive").await?;
    let (own, reply) = (turn_of(pool, id).await?, turn_of(pool, other).await?);
    sqlx::query("UPDATE memory.turn_facts SET next_genuine_turn_id = $2 WHERE session_id = $1")
        .bind(id)
        .bind(reply)
        .execute(pool)
        .await?;
    assert_eq!(claimable(pool, b, id).await?, 1);
    for turn in [Some(own), Some(reply), None] {
        leave_out(pool, id, turn).await?;
        assert_eq!(claimable(pool, b, id).await?, 0, "{turn:?}");
        take_back_in(pool, id).await?;
        assert_eq!(claimable(pool, b, id).await?, 1, "withdrawn: {turn:?}");
    }
    fx.db.cleanup().await
}

#[tokio::test]
async fn turn_judge_judges_settled_turn_once_session_ended() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let b = bundle(pool).await?;
    let id = session_with_turn(pool, fx.sentinel, "interactive").await?;
    assert_eq!(claimable(pool, b, id).await?, 0);
    sqlx::query(
        "UPDATE sessions.sessions SET ended_at = now(), ended_reason = 'killed' WHERE id = $1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    assert_eq!(
        claimable(pool, b, id).await?,
        1,
        "ended: the settled turn is judged"
    );
    judge(pool, b, id).await?;
    assert_eq!(claimable(pool, b, id).await?, 0);

    let quiet = session_with_turn(pool, fx.sentinel, "interactive").await?;
    sqlx::query(
        "UPDATE sessions.sessions SET last_seen = now() - interval '21 hours' WHERE id = $1",
    )
    .bind(quiet)
    .execute(pool)
    .await?;
    assert_eq!(claimable(pool, b, quiet).await?, 1, "quiet 20 h: judged");
    sqlx::query(
        "UPDATE sessions.sessions SET last_seen = now() - interval '25 hours' WHERE id = $1",
    )
    .bind(quiet)
    .execute(pool)
    .await?;
    assert_eq!(
        claimable(pool, b, quiet).await?,
        0,
        "quiet past the 24 h window: left alone"
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn turn_judge_skips_ask_kit_session() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let b = bundle(pool).await?;
    let ask_kit = session_with_turn(pool, fx.sentinel, "ask_kit").await?;
    replied(pool, ask_kit).await?;
    assert_eq!(claimable(pool, b, ask_kit).await?, 0);
    let seat = session_with_turn(pool, fx.sentinel, "fleet_seat").await?;
    replied(pool, seat).await?;
    assert_eq!(claimable(pool, b, seat).await?, 0);
    fx.db.cleanup().await
}

async fn started_by(pool: &PgPool, session_id: i64, kind: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.turn_facts SET prompt_kind = $2, prompt_kind_at_close = $2
          WHERE session_id = $1",
    )
    .bind(session_id)
    .bind(kind)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn turn_judge_takes_a_launcher_turn_and_leaves_a_peers_and_a_machines() -> anyhow::Result<()>
{
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let b = bundle(pool).await?;
    for (kind, expected) in [("launcher", 1), ("peer-message", 0), ("loop-wakeup", 0)] {
        let id = session_with_turn(pool, fx.sentinel, "interactive").await?;
        started_by(pool, id, kind).await?;
        replied(pool, id).await?;
        assert_eq!(claimable(pool, b, id).await?, expected, "{kind}");
    }
    fx.db.cleanup().await
}
