-- The lessons that a decision kept back for sure (decisions.lesson_holds, and decisions.past_lesson_holds for the
-- decisions from before one knew its request), whose window has closed and that were
-- not read by a current source, or whose turn was read again since. The window is that of a supply: the turn of
-- the request the decision was for and the machine turns after it, up to the operator's next message. That
-- request is the one decisions.attempt_requests or decisions.past_lesson_requests names, never one found by time. $1: how many, $2: closed before,
-- $3: the current sources.
WITH holds AS (
    SELECT * FROM decisions.lesson_holds
     UNION ALL
    SELECT * FROM decisions.past_lesson_holds
),
asked AS MATERIALIZED (
    SELECT h.item_id, h.lesson_id, h.lesson_revision, h.session_id, h.request_id, h.turn_id, h.agent,
           h.began_at, h.asked_at, known.checked_at, known.source,
           known.evidence ? 'change_event' AND NOT EXISTS (
               SELECT 1 FROM decisions.proven_git_moves m
                WHERE m.event_id = (known.evidence ->> 'change_event')::bigint
                  AND m.session_id = h.session_id) AS proof_is_gone
      FROM holds h
      LEFT JOIN decisions.lesson_candidate_receipts known ON known.item_id = h.item_id
     WHERE h.asked_at >= $2::timestamptz - interval '45 days' AND h.asked_at < $2::timestamptz
),
windows AS (
    SELECT w.*, array_append(coalesce(f.reply_window_segment_ids, '{}'), w.turn_id) AS turns,
           greatest(ot.closed_at, segments.closed_at) AS closed_at,
           greatest(f.built_at, segments.built_at) AS built_at,
           coalesce(ot.closed_at IS NOT NULL AND f.next_state <> 'pending' AND segments.open = 0
               AND greatest(ot.closed_at, segments.closed_at) < $2::timestamptz, false) AS closed
      FROM asked w
      LEFT JOIN memory.operator_turns ot ON ot.id = w.turn_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = w.turn_id
     CROSS JOIN LATERAL (
           SELECT count(*) FILTER (WHERE st.closed_at IS NULL) AS open, max(st.closed_at) AS closed_at,
                  max(sf.built_at) AS built_at
             FROM memory.operator_turns st
             LEFT JOIN memory.turn_facts sf ON sf.operator_turn_id = st.id
            WHERE st.id = ANY (f.reply_window_segment_ids)) segments
),
due AS (
    SELECT w.* FROM windows w
     WHERE (w.closed OR w.asked_at < $2::timestamptz - interval '14 days')
       AND (w.checked_at IS NULL OR w.source <> ALL ($3::text[]) OR w.built_at > w.checked_at
            OR w.proof_is_gone)
     ORDER BY w.asked_at DESC, w.item_id DESC
     LIMIT $1::bigint
)
SELECT d.item_id, d.lesson_id, d.lesson_revision, d.session_id, d.request_id, d.agent,
       coalesce(d.turn_id, 0) AS turn_id, array_remove(d.turns, NULL) AS turns, d.began_at, d.closed,
       CASE WHEN d.closed THEN d.closed_at ELSE d.asked_at + interval '14 days' END AS closed_at,
       CASE WHEN l.revision = d.lesson_revision THEN l.text END AS text,
       answered.unfinished
  FROM due d
  JOIN memory.lessons l ON l.id = d.lesson_id
 CROSS JOIN LATERAL (
       SELECT count(*) FILTER (WHERE st.code <> 'complete') AS unfinished
         FROM requests.requests q
         JOIN requests.statuses st ON st.id = q.status_id
         JOIN requests.turn_origins origin ON origin.id = q.turn_origin_id
        WHERE q.operator_turn_id = ANY (d.turns) AND q.id >= d.request_id
          AND origin.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')) answered
 ORDER BY d.asked_at DESC, d.item_id DESC
