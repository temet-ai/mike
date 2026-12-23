WITH pending AS (
    SELECT i.id, i.supplied_at
      FROM memory.supplied_items i
     WHERE i.supplied_at >= $2
       AND i.supplied_at < $3
       AND i.item_kind <> 'topic'
),
eligible AS (
    SELECT p.id, p.supplied_at, i.item_kind, i.route,
           row_number() OVER (
               PARTITION BY ot.id, i.session_id, coalesce(i.card_hash, 'item:' || i.id::text)
               ORDER BY p.supplied_at, p.id) AS copy
      FROM pending p
      JOIN memory.supplied_items i ON i.id = p.id
      JOIN requests.requests r ON r.id = i.request_id
      JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
      JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
      JOIN sessions.sessions s ON s.id = i.session_id
      LEFT JOIN requests.requests nxt ON nxt.id = f.next_genuine_request_id
      LEFT JOIN state.session_memos m ON m.session_uuid = s.session_uuid
            AND m.kind = 'verdict_deferred' AND m.subkey = i.id::text
      JOIN memory.supply_judgment_inputs rev ON rev.supplied_item_id = i.id
      LEFT JOIN memory.supplied_item_verdicts old ON old.supplied_item_id = i.id
     WHERE ($5::text IS NULL OR m.value IS NULL OR (
           CASE WHEN jsonb_typeof(m.value) = 'string'
                THEN (m.value #>> '{}')::timestamptz <= $6
                ELSE coalesce((m.value->>'until')::timestamptz <= $6, true)
           END
           AND coalesce((m.value->>'failures')::int, 0) < 8
           AND (m.value->>'outcome' IS DISTINCT FROM 'unsure'
                OR m.value->>'rubric' IS DISTINCT FROM $5
                OR m.value->>'source_revision' IS DISTINCT FROM rev.source_revision)))
       AND old.hand_verdict IS NULL
       AND (old.supplied_item_id IS NULL OR
            (m.value->>'purpose' = 'live' AND
             (m.value->>'outcome' IS DISTINCT FROM 'settled'
              OR m.value->>'rubric' IS DISTINCT FROM $5
              OR m.value->>'source_revision' IS DISTINCT FROM rev.source_revision)))
       AND ot.closed_at IS NOT NULL
       AND ot.closed_at < $3
       AND f.next_state <> 'pending'
       AND NOT EXISTS (
           SELECT 1 FROM memory.operator_turns st
            WHERE st.id = ANY(f.reply_window_segment_ids)
              AND (st.closed_at IS NULL OR st.closed_at >= $3))
       AND coalesce(s.kind, 'unknown') = ANY($4::text[])
       AND NOT EXISTS (
           SELECT 1
             FROM memory.supplied_items judged
             JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = judged.id
             JOIN requests.requests jr ON jr.id = judged.request_id
            WHERE i.card_hash IS NOT NULL
              AND judged.id <> i.id
              AND judged.session_id = i.session_id
              AND judged.card_hash = i.card_hash
              AND jr.operator_turn_id = ot.id)
),
ready AS (
    SELECT e.id, e.supplied_at,
           row_number() OVER (
               PARTITION BY e.item_kind, e.route
               ORDER BY e.supplied_at DESC, e.id DESC) AS from_newest,
           row_number() OVER (ORDER BY e.supplied_at, e.id) AS from_oldest
      FROM eligible e
     WHERE e.copy = 1
),
chosen AS (
    -- A fifth of the batch goes to the oldest items, so a steady stream of new ones
    -- cannot hold them back until they leave the lookback.
    SELECT id FROM ready
     ORDER BY from_oldest > $1::bigint / 5, from_newest, supplied_at DESC, id DESC
     LIMIT $1::bigint
)
SELECT i.id AS "id!", i.supplied_at AS "supplied_at!",
       rev.source_revision AS "source_revision!", i.item_kind AS "item_kind!", i.route AS "route!",
       i.item_text AS "item_text!", i.session_id AS "session_id!",
       s.session_uuid AS "session_uuid!", ot.id AS "turn_id!",
       f.prompt_kind AS "prompt_kind!", ot.user_prompt AS "user_prompt?", said.answer AS "final_reply?",
       ot.tools_used AS "tools_used?", ot.files_touched AS "files_touched?",
       ot.reaction AS "reaction?", nxt.human_prompt AS "next_message?",
       f.reply_window_segment_ids AS "span_turn_ids!"
  FROM chosen c
  JOIN memory.supplied_items i ON i.id = c.id
  JOIN memory.supply_judgment_inputs rev ON rev.supplied_item_id = i.id
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
  LEFT JOIN requests.requests nxt ON nxt.id = f.next_genuine_request_id
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[ot.id]) said ON true
 ORDER BY i.supplied_at, i.id
