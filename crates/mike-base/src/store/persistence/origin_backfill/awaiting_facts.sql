-- Sessions with a closed turn of the window that has no facts yet, or whose facts a repair marked out
-- of date. A turn the builder has given up on is left out.
SELECT DISTINCT t.session_id AS "session_id!"
  FROM memory.operator_turns t
  JOIN requests.requests s ON s.id = t.start_request_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
 WHERE s.created_at >= $1 AND s.created_at < $2
   AND t.closed_at IS NOT NULL
   AND t.opened_by IN ('operator', 'launcher')
   AND (f.operator_turn_id IS NULL OR f.max_request_id = 0)
   AND NOT EXISTS (
       SELECT 1
         FROM memory.turn_facts_backstop_attempts a
        WHERE a.operator_turn_id = t.id
          AND a.unbuildable_at IS NOT NULL)
 ORDER BY t.session_id
