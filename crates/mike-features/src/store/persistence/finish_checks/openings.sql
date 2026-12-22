SELECT t.id AS turn_id,
       r.last_user_message AS opening,
       t.final_assistant_text AS answer,
       f.finish_check AS recorded
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  JOIN requests.requests r ON r.id = t.start_request_id
 WHERE t.session_id = ANY($1)
   AND t.closed_at IS NOT NULL
   AND strpos(r.last_user_message, $2) > 0
 ORDER BY t.id
