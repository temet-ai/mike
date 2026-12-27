WITH supplied AS MATERIALIZED (
    -- A held lesson that a draw sent anyway is one of few, and only Claude may judge it. It is listed
    -- first, and waits a month longer than the others for a day on which Claude has room.
    -- One that was chosen and that a draw could have kept back ('model_need') is judged like any chosen one.
    SELECT i.id, i.supplied_at, i.session_id, i.request_id, i.item_kind, i.route, i.card_hash,
           i.item_kind = 'lesson' AND i.route <> 'standing' AND coalesce(i.chance, 1) < 1
               AND need.id IS NULL AS sampled
      FROM memory.supplied_items i
      LEFT JOIN decisions.lesson_draws need
             ON need.attempt_id = i.decision_attempt AND need.lesson_id = i.lesson_id
            AND need.stage = 'model_need'
     WHERE (i.supplied_at >= $2
            OR (i.supplied_at >= $2::timestamptz - interval '31 days'
                AND i.item_kind = 'lesson' AND i.route <> 'standing' AND i.chance < 1
                AND need.id IS NULL))
       AND i.supplied_at < $3
       AND i.session_id <> ALL($7::bigint[])
),
supplied_to AS MATERIALIZED (
    SELECT s.id, s.session_uuid,
           coalesce(l.last_active_at >= $6::timestamptz - interval '1 day', true) AS active
      FROM sessions.sessions s
      JOIN sessions.session_lifecycle l ON l.session_id = s.id
     WHERE s.id IN (SELECT session_id FROM supplied)
       AND coalesce(s.kind, 'unknown') = ANY($4::text[])
),
pending AS MATERIALIZED (
    -- An item that has its answer is asked again only while its session is active.
    -- supply_verdict_history asks again about verdicts of an older question set, on its
    -- own small budget; an unsure answer of a quiet session stands.
    SELECT i.*, m.value AS memo, old.supplied_item_id IS NOT NULL AS has_verdict, known.answered
      FROM supplied i
      JOIN supplied_to s ON s.id = i.session_id
      LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
            AND m.kind = 'verdict_deferred' AND m.subkey = i.id::text
      LEFT JOIN memory.supplied_item_verdicts old ON old.supplied_item_id = i.id
     CROSS JOIN LATERAL (
           SELECT old.supplied_item_id IS NOT NULL
                  OR coalesce(m.value->>'outcome' = 'unsure', false) AS answered) known
     WHERE old.hand_verdict IS NULL
       AND (s.active OR NOT known.answered)
),
eligible AS (
    SELECT p.id, p.supplied_at, p.item_kind, p.route, p.answered, p.sampled,
           row_number() OVER (
               PARTITION BY ot.id, p.session_id, coalesce(p.card_hash, 'item:' || p.id::text)
               ORDER BY p.supplied_at, p.id) AS copy
      FROM pending p
      JOIN requests.requests r ON r.id = p.request_id
      JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
      JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
      JOIN memory.supply_judgment_inputs rev ON rev.supplied_item_id = p.id
     WHERE ($5::text IS NULL OR p.memo IS NULL OR (
           CASE WHEN jsonb_typeof(p.memo) = 'string'
                THEN (p.memo #>> '{}')::timestamptz <= $6
                ELSE coalesce((p.memo->>'until')::timestamptz <= $6, true)
           END
           AND coalesce((p.memo->>'failures')::int, 0) < 8
           AND (p.memo->>'outcome' IS DISTINCT FROM 'unsure'
                OR p.memo->>'rubric' IS DISTINCT FROM $5
                OR p.memo->>'source_revision' IS DISTINCT FROM rev.source_revision)))
       AND (NOT p.has_verdict OR
            (p.memo->>'purpose' = 'live' AND
             (p.memo->>'outcome' IS DISTINCT FROM 'settled'
              OR p.memo->>'rubric' IS DISTINCT FROM $5
              OR p.memo->>'source_revision' IS DISTINCT FROM rev.source_revision)))
       AND ot.closed_at IS NOT NULL
       AND ot.closed_at < $3
       AND f.next_state <> 'pending'
       AND NOT EXISTS (
           SELECT 1 FROM memory.operator_turns st
            WHERE st.id = ANY(f.reply_window_segment_ids)
              AND (st.closed_at IS NULL OR st.closed_at >= $3))
       AND NOT EXISTS (
           SELECT 1
             FROM memory.supplied_items judged
             JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = judged.id
             JOIN requests.requests jr ON jr.id = judged.request_id
            WHERE p.card_hash IS NOT NULL
              AND judged.id <> p.id
              AND judged.session_id = p.session_id
              AND judged.card_hash = p.card_hash
              AND jr.operator_turn_id = ot.id)
),
ready AS (
    SELECT e.id, e.supplied_at, e.sampled,
           row_number() OVER (
               PARTITION BY e.item_kind, e.route
               ORDER BY e.supplied_at DESC, e.id DESC) AS from_newest,
           row_number() OVER (ORDER BY e.answered, e.supplied_at, e.id) AS from_oldest
      FROM eligible e
     WHERE e.copy = 1
),
chosen AS (
    -- A fifth of the batch goes to the oldest items, so a steady stream of new ones
    -- cannot hold them back until they leave the lookback. They are asked last, so one
    -- that stops the pass does not take the new ones with it.
    SELECT id, from_oldest <= $1::bigint / 5 AS held_back FROM ready
     ORDER BY sampled DESC, held_back DESC, from_newest, supplied_at DESC, id DESC
     LIMIT $1::bigint
)
SELECT i.id AS "id!", i.supplied_at AS "supplied_at!",
       rev.source_revision AS "source_revision!", i.item_kind AS "item_kind!", i.route AS "route!",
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
 ORDER BY c.held_back, i.supplied_at, i.id
