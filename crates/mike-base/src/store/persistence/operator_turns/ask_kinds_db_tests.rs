use sqlx::PgPool;

use super::{ProjectionMode, ProjectionParams};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::project_state::fixture::Fixture;
use crate::store::persistence::test_support::seed_session_turns;

struct Asked {
    turn: i64,
    message: i64,
}

async fn asked_then_mail_then_a_message(pool: &PgPool, project: i64) -> anyhow::Result<Asked> {
    let uuid = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now())",
    )
    .bind(uuid)
    .bind(project)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &uuid.to_string(), project, 3).await?;
    let (turn, message): (i64, i64) = sqlx::query_as(
        "WITH placed AS (
             SELECT t.id, t.session_id, t.start_request_id,
                    row_number() OVER (ORDER BY t.start_request_id) AS at
               FROM memory.operator_turns t
               JOIN sessions.sessions s ON s.id = t.session_id
              WHERE s.session_uuid = $1
         ), opened AS (
             UPDATE memory.operator_turns t
                SET opened_by = CASE WHEN p.at = 2 THEN 'machine' ELSE 'operator' END,
                    closed_at = now()
               FROM placed p WHERE t.id = p.id
         ), facts AS (
             INSERT INTO memory.turn_facts
                 (operator_turn_id, session_id, builder_version, built_at, max_request_id,
                  prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
                  next_genuine_request_id, text_chars, text_cut_at, aborted, interrupted,
                  close_cause, ended_on, ended_on_version)
             SELECT a.id, a.session_id, 'test', now(), a.start_request_id, 'genuine', 'genuine',
                    'resolved', 'resolved', m.start_request_id, 0, 0, false, false,
                    'next_prompt', 'none', 'test'
               FROM placed a JOIN placed m ON m.at = 3 WHERE a.at = 1
         ), ledger AS (
             INSERT INTO memory.ask_ledger_entries
                 (session_id, request_id, kind, kind_source, keyword_kind, content)
             SELECT session_id, start_request_id, 'clarification', 'keyword', 'clarification', 'm'
               FROM placed WHERE at = 3
         ), split AS (
             INSERT INTO eval.turn_splits (operator_turn_id, split, split_reason)
             SELECT id, 'dev', 'hash' FROM placed WHERE at = 1
         )
         SELECT a.id, m.start_request_id FROM placed a JOIN placed m ON m.at = 3 WHERE a.at = 1",
    )
    .bind(uuid)
    .fetch_one(pool)
    .await?;
    Ok(Asked { turn, message })
}

async fn label(pool: &PgPool, asked: &Asked, axis: &str, label: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO eval.labels
             (subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis, label,
              tier, method, split, source)
         SELECT 'turn', t.id, t.id, t.session_id, s.session_uuid, $2, $3, 'gold',
                'operator_click', 'dev', 'spa'
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
          WHERE t.id = $1
         RETURNING id",
    )
    .bind(asked.turn)
    .bind(axis)
    .bind(label)
    .fetch_one(pool)
    .await?)
}

async fn withdraw(pool: &PgPool, id: i64) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO eval.labels
             (subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis, label,
              action, tier, method, split, source, supersedes_id)
         SELECT subject_kind, subject_id, operator_turn_id, session_id, session_uuid, axis, label,
                'withdraw', tier, method, split, source, id
           FROM eval.labels WHERE id = $1",
    )
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

async fn kept(persist: &PersistHandle, asked: &Asked) -> anyhow::Result<(String, String)> {
    let params = ProjectionParams {
        live_bundle_id: 1,
        confidence_threshold: 0.5,
        mode: ProjectionMode::ResetWithoutVerdict,
        session_judge_live_bundle_id: 0,
    };
    persist
        .project_turn_outcomes(&[asked.turn], &params)
        .await?;
    Ok(sqlx::query_as(
        "SELECT kind, kind_source FROM memory.ask_ledger_entries WHERE request_id = $1",
    )
    .bind(asked.message)
    .fetch_one(persist.pool())
    .await?)
}

fn is(kind: &str, source: &str) -> (String, String) {
    (kind.to_owned(), source.to_owned())
}

#[tokio::test]
async fn the_ledger_follows_a_label_its_change_and_its_withdrawal() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let asked = asked_then_mail_then_a_message(pool, fx.sentinel).await?;
    assert_eq!(
        kept(&fx.handle, &asked).await?,
        is("clarification", "keyword")
    );
    label(pool, &asked, "reaction", "corrected").await?;
    assert_eq!(kept(&fx.handle, &asked).await?, is("correction", "review"));
    let changed = label(pool, &asked, "reaction", "redirected").await?;
    assert_eq!(kept(&fx.handle, &asked).await?, is("redirect", "review"));
    withdraw(pool, changed).await?;
    let first: i64 = sqlx::query_scalar(
        "SELECT id FROM eval.labels WHERE subject_id = $1 AND label = 'corrected'",
    )
    .bind(asked.turn)
    .fetch_one(pool)
    .await?;
    withdraw(pool, first).await?;
    assert_eq!(
        kept(&fx.handle, &asked).await?,
        is("clarification", "keyword")
    );
    let entries: i64 =
        sqlx::query_scalar("SELECT count(*) FROM memory.ask_ledger_entries WHERE request_id = $1")
            .bind(asked.message)
            .fetch_one(pool)
            .await?;
    assert_eq!(entries, 1);
    fx.db.cleanup().await
}

async fn reviewers_prompt(pool: &PgPool, project: i64) -> anyhow::Result<i64> {
    let uuid = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen, kind,
                                        kind_rule)
         VALUES ($1, $2, now(), now(), 'interactive', 'entrypoint_cli')",
    )
    .bind(uuid)
    .bind(project)
    .execute(pool)
    .await?;
    seed_session_turns(pool, &uuid.to_string(), project, 1).await?;
    Ok(sqlx::query_scalar(
        "WITH typed AS (
             UPDATE memory.operator_turns t SET opened_by = 'operator', closed_at = now()
               FROM sessions.sessions s
              WHERE s.id = t.session_id AND s.session_uuid = $1
             RETURNING t.id, t.session_id, t.start_request_id
         ), filed AS (
             INSERT INTO memory.turn_facts
                 (operator_turn_id, session_id, builder_version, built_at, max_request_id,
                  prompt_kind, prompt_kind_at_close, next_state, next_state_at_close, text_chars,
                  text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version)
             SELECT id, session_id, 'test', now(), start_request_id, 'genuine', 'genuine',
                    'pending', 'pending', 0, 0, false, false, 'next_prompt', 'none', 'test'
               FROM typed
         )
         SELECT id FROM typed",
    )
    .bind(uuid)
    .fetch_one(pool)
    .await?)
}

async fn draw_a_blind_check(pool: &PgPool, asked: &Asked, typed_in: i64) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "WITH due AS (
             INSERT INTO decisions.opportunities
                 (id, point, variant, subject_key, group_key, eligibility, first_asked_at,
                  known_until, operator_turn_id)
             VALUES (gen_random_uuid(), 'turn_judge', 'turn_judge_v5', 'turn:' || $1, 'g',
                     'eligible', now(), now(), $1)
             RETURNING id
         ), facts AS (
             INSERT INTO decisions.snapshots (opportunity_id, state_hash) SELECT id, 'x' FROM due
         ), item AS (
             INSERT INTO decisions.items
                 (opportunity_id, question_key, axis, item_key, position, target_type)
             SELECT id, 'reaction', 'reaction', 'turn:' || $1, 0, 'choice' FROM due
             RETURNING id
         )
         INSERT INTO decisions.blind_checks
             (item_id, session_id, offered, stratum, chance, is_uniform, drawn_at, opened_at)
         SELECT item.id, t.session_id,
                decisions.blind_offer(
                    '{\"type\": \"choice\", \"criteria\": {\"corrected\": \"\", \"accepted\": \"\"}}', NULL),
                'uncertain', 0.5, true, t.created_at - interval '2 minutes',
                t.created_at - interval '1 minute'
           FROM item CROSS JOIN memory.operator_turns t
          WHERE t.id = $2
         RETURNING id",
    )
    .bind(asked.turn)
    .bind(typed_in)
    .fetch_one(pool)
    .await?)
}

async fn answer_a_blind_check(
    pool: &PgPool,
    asked: &Asked,
    (says, typed_in): (&str, i64),
) -> anyhow::Result<()> {
    let check = draw_a_blind_check(pool, asked, typed_in).await?;
    sqlx::query(
        "WITH typed AS (
             UPDATE memory.operator_turns
                SET user_prompt = 'blind check ' || $1::bigint || ': ' || $2::text
              WHERE id = $3
             RETURNING id, created_at
         )
         UPDATE decisions.blind_checks b
            SET answered_at = now(), said_at = t.created_at, answer = $2,
                proof = 'check:' || b.id || '/turn:' || t.id
           FROM typed t
          WHERE b.id = $1",
    )
    .bind(check)
    .bind(says)
    .bind(typed_in)
    .execute(pool)
    .await?;
    Ok(())
}

#[tokio::test]
async fn only_an_answer_with_its_proof_is_the_operators_and_it_wins_over_a_review()
-> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let asked = asked_then_mail_then_a_message(pool, fx.sentinel).await?;
    let typed_in = reviewers_prompt(pool, fx.sentinel).await?;
    answer_a_blind_check(pool, &asked, ("corrected", typed_in)).await?;
    assert_eq!(
        kept(&fx.handle, &asked).await?,
        is("correction", "operator")
    );
    label(pool, &asked, "reaction", "accepted").await?;
    assert_eq!(
        kept(&fx.handle, &asked).await?,
        is("correction", "operator")
    );
    sqlx::query(
        "UPDATE memory.turn_facts SET prompt_kind = 'peer-message' WHERE operator_turn_id = $1",
    )
    .bind(typed_in)
    .execute(pool)
    .await?;
    assert_eq!(
        kept(&fx.handle, &asked).await?,
        is("clarification", "review"),
        "without its proof the answer no longer counts"
    );
    fx.db.cleanup().await
}

#[tokio::test]
async fn a_label_on_the_delivery_alone_never_calls_the_kind_reviewed() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let asked = asked_then_mail_then_a_message(pool, fx.sentinel).await?;
    label(pool, &asked, "delivery", "partial").await?;
    let (_, source) = kept(&fx.handle, &asked).await?;
    assert_eq!(source, "keyword");
    fx.db.cleanup().await
}

#[tokio::test]
async fn a_program_that_sends_work_back_never_leaves_a_correction() -> anyhow::Result<()> {
    let fx = Fixture::new().await?;
    let pool = fx.handle.pool();
    let asked = asked_then_mail_then_a_message(pool, fx.sentinel).await?;
    label(pool, &asked, "reaction", "corrected").await?;
    assert_eq!(kept(&fx.handle, &asked).await?, is("correction", "review"));
    sqlx::query(
        "UPDATE memory.operator_turns SET opened_by = 'launcher' WHERE start_request_id = $1",
    )
    .bind(asked.message)
    .execute(pool)
    .await?;
    assert_eq!(
        kept(&fx.handle, &asked).await?,
        is("clarification", "keyword")
    );
    fx.db.cleanup().await
}
