WITH turns AS (
        SELECT t.id, t.start_request_id, t.opened_by, f.prompt_kind,
               coalesce(t.user_prompt, '') AS message,
               coalesce(t.closed_at <= $2, false) OR coalesce(r.completed_at <= $2, false) AS closed
          FROM memory.operator_turns t
          LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
          LEFT JOIN requests.requests r ON r.id = f.stop_request_id
         WHERE t.session_id = $1
           AND t.created_at <= $2
    )
SELECT t.id AS turn_id, t.opened_by, t.prompt_kind, t.message, t.closed, c.answer AS closing_reply, c.missing
  FROM turns t
  LEFT JOIN memory.turn_closings(ARRAY(SELECT id FROM turns WHERE closed)) c ON c.turn_id = t.id
 ORDER BY t.start_request_id, t.id
