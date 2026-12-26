use sqlx::PgPool;
use uuid::Uuid;

const REVIEWER: &str = "
INSERT INTO sessions.sessions (session_uuid, project_id, kind, first_seen, last_seen)
SELECT $1, s.project_id, 'interactive', now(), now()
  FROM memory.supplied_items i JOIN sessions.sessions s ON s.id = i.session_id
 WHERE i.id = $2
RETURNING id";

const ASKED: &str = r#"
WITH given AS (
    SELECT i.id, i.session_id, r.id AS request_id, r.project_id, r.operator_turn_id,
           f.next_genuine_request_id AS next_id, coalesce(g.available_at, now()) AS said_at
      FROM memory.supplied_items i
      JOIN requests.requests r ON r.id = i.request_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
      LEFT JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
     WHERE i.id = $1
), message AS (
    INSERT INTO requests.requests
           (session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop, status_id,
            params, last_user_message, human_prompt, turn_type_id, turn_origin_id, created_at, completed_at)
    SELECT g.session_id, g.project_id, m.id, '/v1/messages', false, 1, false, st.id, '{}', '',
           'No, not like that.', tt.id, o.id, now(), now()
      FROM given g, requests.methods m, requests.statuses st, requests.turn_types tt, requests.turn_origins o
     WHERE g.next_id IS NULL AND m.code = 'POST' AND st.code = 'complete' AND tt.code = 'user_prompt'
       AND o.code = 'primary'
    RETURNING id
), turn AS (
    INSERT INTO memory.operator_turns
           (session_id, project_id, start_request_id, end_request_id, outcome_id, classified_at, closed_at,
            created_at)
    SELECT g.session_id, g.project_id, g.request_id, g.request_id, t.id, now(), now(), now()
      FROM given g JOIN memory.turn_outcomes t ON t.code = 'unknown'
     WHERE g.operator_turn_id IS NULL
    RETURNING id
), whole AS (
    SELECT g.*, coalesce(g.operator_turn_id, (SELECT id FROM turn)) AS turn_id,
           coalesce(g.next_id, (SELECT id FROM message)) AS message_id
      FROM given g
), linked AS (
    UPDATE requests.requests r SET operator_turn_id = w.turn_id
      FROM whole w WHERE r.id = w.request_id AND r.operator_turn_id IS NULL
), facts AS (
    INSERT INTO memory.turn_facts
           (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
            prompt_kind_at_close, next_state, next_state_at_close, next_genuine_request_id, text_chars,
            text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version)
    SELECT w.turn_id, w.session_id, 'test', now(), w.request_id, 'genuine', 'genuine', 'resolved',
           'none_session_settled', w.message_id, 0, 0, false, false, 'next_prompt', 'none', 'test'
      FROM whole w
        ON CONFLICT (operator_turn_id) DO UPDATE
       SET next_state = 'resolved', next_genuine_request_id = excluded.next_genuine_request_id
), decision AS (
    INSERT INTO decisions.opportunities
           (id, point, variant, subject_key, group_key, eligibility, first_asked_at, known_until, session_id,
            operator_turn_id)
    SELECT gen_random_uuid(), 'supply_verdict', 'supply_verdict_v6', 'supplied_item:' || w.id, 'a test',
           'eligible', w.said_at, w.said_at, w.session_id, w.turn_id
      FROM whole w
    RETURNING id
), snapshot AS (
    INSERT INTO decisions.snapshots (opportunity_id, state_hash, sources)
    SELECT d.id, 'h',
           jsonb_build_array(jsonb_build_object('kind', 'turn', 'id', w.turn_id::text),
                             jsonb_build_object('kind', 'request', 'id', w.message_id::text))
      FROM decision d CROSS JOIN whole w
), item AS (
    INSERT INTO decisions.items
           (opportunity_id, question_key, axis, item_key, position, target_type, session_id, operator_turn_id)
    SELECT d.id, 'next_message_corrects_memory', 'next_message_corrects_memory', 'supplied_item:' || w.id, 0,
           'yes_no', w.session_id, w.turn_id
      FROM decision d CROSS JOIN whole w
    RETURNING id
)
INSERT INTO decisions.blind_checks
       (item_id, session_id, offered, stratum, chance, is_uniform, drawn_at, opened_at)
SELECT i.id, $2, '[{"answer": "yes", "value": "true"}, {"answer": "no", "value": "false"}]', 'uncertain', 0.5,
       true, w.said_at - interval '2 minutes', w.said_at - interval '1 minute'
  FROM item i CROSS JOIN whole w
RETURNING id"#;

const REPLIED: &str = "
WITH asked AS (
    SELECT b.id, b.session_id, s.project_id, b.opened_at + interval '1 minute' AS said_at
      FROM decisions.blind_checks b JOIN sessions.sessions s ON s.id = b.session_id
     WHERE b.id = $1
), carried AS (
    INSERT INTO requests.requests
           (session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop, status_id,
            params, last_user_message, human_prompt, turn_type_id, turn_origin_id, created_at, completed_at)
    SELECT a.session_id, a.project_id, m.id, '/v1/messages', false, 1, false, st.id, '{}', '', '', tt.id, o.id,
           a.said_at, a.said_at
      FROM asked a, requests.methods m, requests.statuses st, requests.turn_types tt, requests.turn_origins o
     WHERE m.code = 'POST' AND st.code = 'complete' AND tt.code = 'user_prompt' AND o.code = 'primary'
    RETURNING id
), turn AS (
    INSERT INTO memory.operator_turns
           (session_id, project_id, start_request_id, end_request_id, outcome_id, classified_at, closed_at,
            created_at, opened_by, user_prompt)
    SELECT a.session_id, a.project_id, c.id, c.id, t.id, now(), now(), a.said_at, 'operator',
           'blind check ' || a.id || ': ' || $2
      FROM asked a CROSS JOIN carried c JOIN memory.turn_outcomes t ON t.code = 'unknown'
    RETURNING id, session_id, start_request_id
), facts AS (
    INSERT INTO memory.turn_facts
           (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
            prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
            interrupted, close_cause, ended_on, ended_on_version)
    SELECT t.id, t.session_id, 'test', now(), t.start_request_id, 'genuine', 'genuine',
           'none_session_settled', 'none_session_settled', 0, 0, false, false, 'next_prompt', 'none', 'test'
      FROM turn t
)
UPDATE decisions.blind_checks b
   SET said_at = a.said_at, answered_at = a.said_at,
       answer = CASE $2 WHEN 'yes' THEN 'true' ELSE 'false' END,
       proof = 'check:' || b.id || '/turn:' || t.id
  FROM asked a CROSS JOIN turn t
 WHERE b.id = a.id AND b.proof IS NULL";

pub async fn seed_blind_reply(pool: &PgPool, check: i64, says: &str) -> anyhow::Result<()> {
    sqlx::query(REPLIED)
        .bind(check)
        .bind(says)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn seed_corrections(pool: &PgPool, items: &[i64]) -> anyhow::Result<Vec<i64>> {
    let Some(first) = items.first() else {
        return Ok(Vec::new());
    };
    let reviewer: i64 = sqlx::query_scalar(REVIEWER)
        .bind(Uuid::new_v4())
        .bind(first)
        .fetch_one(pool)
        .await?;
    let mut checks = Vec::with_capacity(items.len());
    for item in items {
        let check: i64 = sqlx::query_scalar(ASKED)
            .bind(item)
            .bind(reviewer)
            .fetch_one(pool)
            .await?;
        seed_blind_reply(pool, check, "yes").await?;
        checks.push(check);
    }
    Ok(checks)
}
