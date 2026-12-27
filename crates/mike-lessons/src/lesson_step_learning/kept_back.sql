-- One row for each lesson that a live decision kept back for sure (decisions.lesson_holds, asked again on every
-- read), and whose window shows whether it came up all the same (decisions.lesson_candidate_receipts). $1: since when, $2: the point, $3: the question set,
-- $4: how the question about the lesson begins, $5: how the question that the receipt answers begins.
-- The two are the same after a tool step. At a prompt a lesson for one situation is asked about twice, and the
-- receipt answers the second question: whether the work comes to that situation.
-- The request, the decision and the revision of the lesson are matched by id. A lesson counts once for a turn of
-- an agent, with its first decision there: the later ones are read from the same work.
-- acted is mike's answer to the question itself, so it is there only where the two are the same. A lesson that is
-- not due yet was found to be about the work. The other columns are those of given.sql: a lesson that stayed back
-- cannot have made the session do anything.
WITH first AS MATERIALIZED (
    SELECT DISTINCT ON (h.session_id, h.turn_id, h.agent, h.lesson_id)
           g.item_id, g.lesson_id, g.lesson_revision, g.session_id, g.applicable, g.both_ways, g.available_at,
           (g.evidence ->> 'moment_came')::boolean AS moment_came,
           (g.evidence ->> 'names_seen')::boolean AS names_seen, g.source_key, h.turn_id, h.opportunity_id, h.attempt_id, h.asked_at, h.action, h.question_key AS about
      FROM decisions.lesson_candidate_receipts g
      JOIN decisions.lesson_holds h ON h.item_id = g.item_id
      JOIN decisions.opportunities o ON o.id = h.opportunity_id AND o.point = $2
     WHERE h.variant = $3 AND h.question_key = $4::text || h.lesson_id
       AND h.asked_at >= $1::timestamptz
     ORDER BY h.session_id, h.turn_id, h.agent, h.lesson_id, h.asked_at, h.item_id
),
decided AS (
    SELECT f.*, asked.item_key, asked.question_key,
           CASE WHEN $4::text = $5::text
                THEN CASE f.action WHEN 'held' THEN 'false' WHEN 'not_yet' THEN 'true' END END AS acted,
           coalesce(seen.features -> asked.question_key, seen.features -> f.about) AS numbers,
           coalesce(nullif(seen.state, '{}'), said.state) AS state, said.questions
      FROM first f
      JOIN decisions.items asked
        ON asked.opportunity_id = f.opportunity_id AND asked.question_key = $5::text || f.lesson_id
      JOIN decisions.attempts a ON a.id = f.attempt_id
      JOIN decisions.snapshots seen ON seen.opportunity_id = f.opportunity_id
      JOIN decisions.records said ON said.id = coalesce(a.record_id, a.reused_record_id)
     WHERE f.both_ways AND f.applicable IS NOT NULL
)
SELECT d.session_id, decisions.learning_group(d.session_id) AS family, d.item_key, d.question_key, d.asked_at,
       d.available_at, d.applicable AS applied, d.moment_came, d.names_seen, d.applicable AS came_up_by_itself,
       work.was_done AS worked, d.acted, d.numbers, d.source_key,
       decisions.learning_origin('lesson', l.id::text) AS lesson, d.turn_id, d.state, d.questions
  FROM decided d
  JOIN memory.lessons l ON l.id = d.lesson_id AND l.revision = d.lesson_revision
  LEFT JOIN memory.turn_facts t ON t.operator_turn_id = d.turn_id
 CROSS JOIN LATERAL (
       SELECT EXISTS (
              SELECT 1 FROM tools.uses u JOIN requests.requests q ON q.id = u.request_id
               WHERE q.operator_turn_id = d.turn_id
                  OR q.operator_turn_id = ANY (t.reply_window_segment_ids)) AS was_done) work
 WHERE jsonb_typeof(d.state) = 'object' AND d.state <> '{}'
   AND NOT EXISTS (
       SELECT 1 FROM decisions.lesson_draws w
        WHERE w.attempt_id = d.attempt_id AND w.lesson_id = d.lesson_id AND w.stage = 'match')
 ORDER BY d.asked_at, d.item_id
