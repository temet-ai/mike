WITH candidates AS (
SELECT i.id, v.judged_at,
       CASE v.verdict WHEN 'used' THEN 0 WHEN 'came_back' THEN 0
            WHEN 'corrected_anyway' THEN 1 WHEN 'ignored' THEN 1 ELSE 2 END AS rank
  FROM memory.supplied_item_verdicts v
  JOIN memory.supplied_items i ON i.id = v.supplied_item_id
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
  LEFT JOIN requests.requests nxt ON nxt.id = f.next_genuine_request_id
  LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
       AND m.kind = 'verdict_deferred' AND m.subkey = i.id::text
  JOIN memory.supply_judgment_inputs rev ON rev.supplied_item_id = i.id
 WHERE v.hand_verdict IS NULL
   AND ((v.question_set IS NOT NULL AND v.question_set <> ALL($2::text[]))
        OR (m.value->>'purpose' = 'history' AND
            (m.value->>'outcome' IS DISTINCT FROM 'settled'
             OR m.value->>'rubric' IS DISTINCT FROM $3
             OR m.value->>'source_revision' IS DISTINCT FROM rev.source_revision)))
   AND ($3::text IS NULL OR m.value IS NULL OR (
           CASE WHEN jsonb_typeof(m.value) = 'string'
                THEN (m.value #>> '{}')::timestamptz <= $4
                ELSE coalesce((m.value->>'until')::timestamptz <= $4, true)
           END
           AND coalesce((m.value->>'failures')::int, 0) < 8
           AND (m.value->>'outcome' IS DISTINCT FROM 'unsure'
                OR m.value->>'rubric' IS DISTINCT FROM $3
                OR m.value->>'source_revision' IS DISTINCT FROM rev.source_revision)))
), chosen AS (
    SELECT id, judged_at, rank FROM candidates
     ORDER BY rank, judged_at, id LIMIT $1::bigint
)
SELECT i.id AS "id!", i.supplied_at AS "supplied_at!",
       rev.source_revision AS "source_revision!",
       i.item_kind AS "item_kind!", i.route AS "route!",
       i.item_text AS "item_text!", i.lesson_id AS "lesson_id?", i.thread_id AS "thread_id?",
       i.session_id AS "session_id!",
       s.session_uuid AS "session_uuid!", ot.id AS "turn_id!",
       f.prompt_kind AS "prompt_kind!", ot.user_prompt AS "user_prompt?", said.answer AS "final_reply?",
       ot.tools_used AS "tools_used?", ot.files_touched AS "files_touched?",
       nxt.id AS "next_request_id?", nxt.human_prompt AS "next_message?",
       f.reply_window_segment_ids AS "span_turn_ids!",
       CASE WHEN need.id IS NOT NULL THEN 1
            WHEN i.decision_known IS FALSE THEN i.chance ELSE coalesce(i.chance, 1) END AS "chance?"
  FROM chosen c
  JOIN memory.supplied_items i ON i.id = c.id
  LEFT JOIN decisions.lesson_draws need
         ON need.attempt_id = i.decision_attempt AND need.lesson_id = i.lesson_id
        AND need.stage = 'model_need'
  JOIN memory.supply_judgment_inputs rev ON rev.supplied_item_id = i.id
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
  LEFT JOIN requests.requests nxt ON nxt.id = f.next_genuine_request_id
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[ot.id]) said ON true
 ORDER BY c.rank, c.judged_at, c.id
