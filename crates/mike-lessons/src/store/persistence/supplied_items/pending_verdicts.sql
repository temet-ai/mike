WITH pending AS (
    SELECT i.id, i.supplied_at
      FROM memory.supplied_items i
     WHERE i.supplied_at >= $2
       AND i.supplied_at < $3
       AND i.item_kind <> 'topic'
       AND NOT EXISTS (
           SELECT 1 FROM memory.supplied_item_verdicts v WHERE v.supplied_item_id = i.id)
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
      JOIN sessions.session_lifecycle l ON l.session_id = i.session_id
     WHERE ot.closed_at IS NOT NULL
       AND ot.closed_at < $3
       AND f.next_state <> 'pending'
       AND NOT EXISTS (
           SELECT 1 FROM memory.operator_turns st
            WHERE st.id = ANY(f.reply_window_segment_ids)
              AND (st.closed_at IS NULL OR st.closed_at >= $3))
       AND coalesce(s.kind, 'unknown') = ANY($4::text[])
       AND (l.last_active_at IS NULL OR l.last_active_at >= $5)
       AND NOT EXISTS (
           SELECT 1
             FROM memory.supplied_items judged
             JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = judged.id
             JOIN requests.requests jr ON jr.id = judged.request_id
            WHERE i.card_hash IS NOT NULL
              AND judged.session_id = i.session_id
              AND judged.card_hash = i.card_hash
              AND jr.operator_turn_id = ot.id)
),
ready AS (
    SELECT e.id, e.supplied_at,
           row_number() OVER (
               PARTITION BY e.item_kind, e.route
               ORDER BY e.supplied_at DESC, e.id DESC) AS from_newest
      FROM eligible e
     WHERE e.copy = 1
),
chosen AS (
    SELECT id FROM ready
     ORDER BY from_newest, supplied_at DESC, id DESC
     LIMIT $1::bigint
)
SELECT i.id AS "id!", i.item_kind AS "item_kind!", i.route AS "route!",
       i.item_text AS "item_text!", i.session_id AS "session_id!",
       s.session_uuid AS "session_uuid!", ot.id AS "turn_id!",
       ot.user_prompt AS "user_prompt?", ot.final_assistant_text AS "final_assistant_text?",
       ot.tools_used AS "tools_used?", ot.files_touched AS "files_touched?",
       ot.reaction AS "reaction?", nxt.human_prompt AS "next_message?",
       f.reply_window_segment_ids AS "span_turn_ids!"
  FROM chosen c
  JOIN memory.supplied_items i ON i.id = c.id
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN requests.requests r ON r.id = i.request_id
  JOIN memory.operator_turns ot ON ot.id = r.operator_turn_id
  JOIN memory.turn_facts f ON f.operator_turn_id = ot.id
  LEFT JOIN requests.requests nxt ON nxt.id = f.next_genuine_request_id
 ORDER BY i.supplied_at, i.id
