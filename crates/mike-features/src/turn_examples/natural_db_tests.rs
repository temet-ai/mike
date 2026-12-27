use chrono::{DateTime, SubsecRound as _, Utc};
use sqlx::PgPool;

use super::outcomes::DIRECT;
use super::sync_at;
use crate::judge_worker::ownership_test_support::seed_turns;
use crate::store::persistence::test_support::TestDb;

type Counted = (String, Option<String>, DateTime<Utc>, bool);

async fn push_through_a_script(pool: &PgPool, turn: i64) -> anyhow::Result<()> {
    sqlx::query(
        "WITH asked AS (
             UPDATE memory.operator_turns SET tool_call_count = 1 WHERE id = $1
             RETURNING id, session_id, project_id, start_request_id
         ), used AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id,
                                     created_at)
             SELECT 'toolu_' || gen_random_uuid(), start_request_id, 0, 'Bash',
                    jsonb_build_object('command', './ship.sh'), session_id, now() - interval '90 minutes'
               FROM asked
             RETURNING id, request_id, session_id
         ), returned AS (
             INSERT INTO tools.results (request_id, tool_use_id, ord, is_error, content,
                                        content_sha256, content_bytes, session_id, created_at)
             SELECT request_id, id, 0, false, to_jsonb('sent 1a2b3c4'::text), '', 0, session_id,
                    now() - interval '88 minutes'
               FROM used
         )
         INSERT INTO workspace.change_events
             (project_id, checkout, at, kind, session_id, paths, subject, detail)
         SELECT a.project_id, '/x', now() - interval '89 minutes', 'push', a.session_id, '{}'::text[], 'x',
                jsonb_build_object('author', 'shell', 'named_by_tool_use_id', u.id,
                                   'new', '1a2b3c4d5e6f7a8b9c0d')
           FROM asked a, used u",
    )
    .bind(turn)
    .execute(pool)
    .await?;
    Ok(())
}

async fn answered_live(pool: &PgPool, turn: i64, at: DateTime<Utc>) -> anyhow::Result<()> {
    sqlx::query(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                 (id, point, variant, subject_key, group_key, eligibility, session_id,
                  operator_turn_id, first_asked_at, known_until)
             SELECT gen_random_uuid(), 'turn_judge', 'turn_judge_stop_v1', 'turn:' || t.id, 'g',
                    'eligible', t.session_id, t.id, $2, t.closed_at
               FROM memory.operator_turns t WHERE t.id = $1
             RETURNING id
         ), tried AS (
             INSERT INTO decisions.attempts
                 (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
             SELECT gen_random_uuid(), id, 'active', 'fresh', 'answered', 'local/x', 'r', $2 FROM due
             RETURNING id, opportunity_id
         ), item AS (
             INSERT INTO decisions.items
                 (opportunity_id, question_key, axis, item_key, position, target_type)
             SELECT id, 'shipment_happened', 'shipment_happened', 'turn:' || $1::text, 0, 'yes_no'
               FROM due
             RETURNING id
         )
         INSERT INTO decisions.effects
             (attempt_id, opportunity_id, item_id, consumer, action, effective, destination,
              status, receipt, decided_at, delivered_at, deliveries)
         SELECT t.id, t.opportunity_id, i.id, 'turn_history', 'kept_as_an_estimate', 'false'::jsonb,
                'turn:' || $1::text, 'delivered', 'turn_verdict:1', $2, $2, 1
           FROM tried t, item i",
    )
    .bind(turn)
    .bind(at)
    .execute(pool)
    .await?;
    Ok(())
}

async fn counted(pool: &PgPool) -> anyhow::Result<Vec<Counted>> {
    Ok(sqlx::query_as(
        "SELECT e.target, e.incumbent, e.decided_at, e.whole_point
           FROM decisions.learning_evidence e
           JOIN decisions.items i ON i.item_key = e.item_key AND i.axis = e.axis
          WHERE e.source = $1",
    )
    .bind(DIRECT)
    .fetch_all(pool)
    .await?)
}

#[tokio::test]
async fn a_push_stands_beside_the_live_answer_until_its_proof_is_gone() -> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = server.acquire_isolated().await?;
    let persist = db.persist().await?;
    let turns = seed_turns(&persist, 1).await?;
    let (pool, now) = (persist.pool(), Utc::now().trunc_subsecs(3));
    push_through_a_script(pool, turns[0]).await?;
    answered_live(pool, turns[0], now).await?;

    let first = sync_at(&persist, now).await?;
    assert_eq!((first.natural.added, first.compared), (1, 1));
    let beside = ("true".to_owned(), Some("false".to_owned()), now, false);
    assert_eq!(counted(pool).await?, [beside]);

    let again = sync_at(&persist, now).await?;
    assert_eq!((again.natural.written(), again.natural.unchanged), (0, 1));

    sqlx::query("DELETE FROM workspace.change_events")
        .execute(pool)
        .await?;
    let without = sync_at(&persist, now).await?;
    assert_eq!(without.natural.withdrawn, 1);
    assert!(counted(pool).await?.is_empty());
    persist.pool().close().await;
    db.cleanup().await
}
