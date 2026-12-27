-- The old lesson decisions whose request was not looked for yet, newest first, each with the turns of its session
-- that began within ten minutes after the question. One row per turn, and one without a turn where there is none.
-- $1: how many decisions, $2: only decisions from before this time. task: the words that were asked about.
WITH waiting AS MATERIALIZED (
    SELECT o.id AS opportunity_id, o.session_id, a.asked_at, a.record_id
      FROM decisions.opportunities o
      JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active' AND a.outcome = 'answered'
     WHERE o.point = 'lesson_supply' AND o.origin = 'backfill' AND o.mode = 'on'
       AND o.session_id IS NOT NULL AND o.first_asked_at < $2::timestamptz
       AND NOT EXISTS (
           SELECT 1 FROM decisions.past_lesson_requests known WHERE known.opportunity_id = o.id)
     ORDER BY o.first_asked_at DESC, o.id
     LIMIT $1::bigint
)
SELECT w.opportunity_id, coalesce(said.state ->> 'task', '') AS task,
       turn.start_request_id AS request_id, turn.user_prompt AS prompt
  FROM waiting w
  LEFT JOIN decisions.records said ON said.id = w.record_id
  LEFT JOIN memory.operator_turns turn
    ON turn.session_id = w.session_id AND turn.created_at >= w.asked_at
   AND turn.created_at < w.asked_at + interval '10 minutes'
 ORDER BY w.opportunity_id, turn.created_at, turn.id
