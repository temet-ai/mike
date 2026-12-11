WITH old AS (
    SELECT v.supplied_item_id AS id, v.judged_at,
           CASE v.verdict
               WHEN 'used' THEN 0
               WHEN 'came_back' THEN 0
               WHEN 'corrected_anyway' THEN 1
               WHEN 'ignored' THEN 1
               ELSE 2
           END AS rank
      FROM memory.supplied_item_verdicts v
     WHERE v.question_set IS NOT NULL
       AND v.question_set <> $2
       AND v.hand_verdict IS NULL
),
chosen AS (
    SELECT id, judged_at, rank FROM old
     ORDER BY rank, judged_at DESC, id DESC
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
 ORDER BY c.rank, c.judged_at DESC, c.id DESC
