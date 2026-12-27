SELECT n.session_id, r.completed_at + interval '1 minute' AS decided_at
  FROM memory.operator_turns n
 CROSS JOIN LATERAL (
       SELECT t.id
         FROM memory.operator_turns t
        WHERE t.session_id = n.session_id
          AND t.id < n.id
        ORDER BY t.id DESC
        LIMIT 1) s
  JOIN memory.turn_facts e ON e.operator_turn_id = s.id
  JOIN requests.requests r ON r.id = e.stop_request_id
 WHERE n.id = $1
   AND r.completed_at + interval '1 minute' < n.created_at
