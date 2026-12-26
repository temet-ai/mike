-- One row for each lesson that reached a session right after a tool step and whose receipt says whether
-- it came up from there on. $1: since when, $2: the point, $3: the question set.
-- Nothing is matched by time and likeness:
--   the request itself shows that the lesson came after a tool step, in the words of one revision, and
--   that one decision sent it (given_at, lesson_revision and decision_known of the supply);
--   that decision asked about the same revision, and its effect names the supply;
--   it went out with the agent's first request after the decision, so no step lies between the two;
--   a yes names a tool call of that request or a later one. A no is a closed window in which the
--   lesson's moment came up nowhere (lesson_moment_v1).
-- The lesson still has to say what it said then. Once it is reworded or deleted, its numbers describe a text
-- that is gone, so the row is no longer given and the example is withdrawn. Its digest is read in this same
-- statement: from the moment the lesson changes, a stored example does not count either.
-- Only a lesson that could have shown either answer counts, and none that a check by hand contradicts.
-- A held lesson that a draw sent is one of them: acted is then mike's answer, false, and shows a wrong hold when
-- the lesson came up. A held lesson that stayed back has no receipt and gives no row.
WITH sent AS MATERIALIZED (
    SELECT i.id AS item_id, i.lesson_id, i.session_id, i.request_id, i.lesson_revision, i.decision_attempt,
           g.applicable, g.source AS receipt, g.source_key, g.available_at
      FROM memory.supplied_items i
      JOIN decisions.lesson_receipts g ON g.supplied_item_id = i.id
      LEFT JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
     WHERE i.supplied_at >= $1::timestamptz
       AND i.given_at = 'step'
       AND i.decision_known
       AND g.writer = 'session'
       AND g.both_ways
       AND g.applicable IS NOT NULL
       AND g.exposed_at IS NOT NULL
       AND (v.hand_verdict IS NULL OR g.applicable = (v.hand_verdict <> 'not_applicable'))
),
decided AS MATERIALIZED (
    SELECT s.*, a.asked_at, n.item_key, n.question_key, e.effective #>> '{}' AS acted,
           seen.features -> n.question_key AS numbers,
           coalesce(nullif(seen.state, '{}'), said.state) AS state, said.questions
      FROM sent s
      JOIN decisions.attempts a ON a.id = s.decision_attempt AND a.role = 'active'
      JOIN decisions.opportunities o
        ON o.id = a.opportunity_id AND o.point = $2 AND o.variant = $3 AND o.origin = 'live'
       AND o.session_id = s.session_id
      JOIN decisions.items n
        ON n.opportunity_id = o.id AND n.question_key = 'step_' || s.lesson_id
       AND n.item_revision = s.lesson_revision::text
      JOIN decisions.effects e
        ON e.attempt_id = a.id AND e.item_id = n.id AND e.action = 'sent'
       AND e.status = 'delivered' AND e.receipt = 'supplied_item:' || s.item_id
      JOIN decisions.snapshots seen ON seen.opportunity_id = o.id
      JOIN decisions.records said ON said.id = coalesce(a.record_id, a.reused_record_id)
     WHERE a.asked_at >= $1::timestamptz
)
SELECT d.session_id, decisions.learning_group(d.session_id) AS family, d.item_key,
       d.question_key, d.asked_at, d.available_at, d.applicable AS applied, d.acted, d.numbers,
       d.source_key, decisions.learning_origin('lesson', l.id::text) AS lesson,
       carrier.operator_turn_id AS turn_id, d.state, d.questions
  FROM decided d
  JOIN requests.requests carrier ON carrier.id = d.request_id
  JOIN memory.lessons l ON l.id = d.lesson_id AND l.revision = d.lesson_revision
 CROSS JOIN LATERAL (
       SELECT q.id
         FROM requests.requests q
         JOIN requests.turn_origins origin ON origin.id = q.turn_origin_id
        WHERE q.session_id = d.session_id
          AND q.created_at >= d.asked_at
          AND q.claude_code_agent_id IS NOT DISTINCT FROM carrier.claude_code_agent_id
          AND origin.code IN ('primary', 'primary_first', 'subagent', 'workflow_subagent')
        ORDER BY q.created_at, q.id
        LIMIT 1) soonest
  LEFT JOIN tools.uses done
    ON done.id = CASE WHEN d.source_key ~ '^tool:[0-9]{1,18}$'
                      THEN split_part(d.source_key, ':', 2)::bigint END
   AND done.session_id = d.session_id
   AND done.request_id >= d.request_id
 WHERE soonest.id = d.request_id
   AND jsonb_typeof(d.state) = 'object' AND d.state <> '{}'
   AND CASE WHEN d.applicable THEN done.id IS NOT NULL
            ELSE d.receipt = 'lesson_moment_v1' AND d.source_key LIKE 'turn:%' END
 ORDER BY d.item_id
