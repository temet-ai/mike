SELECT t.id AS turn_id, r.id AS request_id, r.id >= t.start_request_id AS in_turn, r.is_tool_loop
  FROM memory.operator_turns t
 CROSS JOIN LATERAL (
       (SELECT e.start_request_id AS id
          FROM memory.operator_turns e
         WHERE e.session_id = t.session_id AND e.id < t.id
         ORDER BY e.id DESC
         LIMIT 3)
       UNION
       SELECT q.id
         FROM requests.requests q
         JOIN requests.turn_origins o ON o.id = q.turn_origin_id
        WHERE q.session_id = t.session_id
          AND q.id BETWEEN t.start_request_id AND t.end_request_id
          AND q.claude_code_agent_id IS NULL
          AND o.code IN ('primary', 'primary_first')
       ) picked
  JOIN requests.requests r ON r.id = picked.id
 WHERE t.id = ANY($1::bigint[])
 ORDER BY t.id, r.id
