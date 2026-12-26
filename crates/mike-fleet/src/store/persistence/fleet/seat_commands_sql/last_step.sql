SELECT r.created_at AS at,
       (st.code IN ('pending', 'streaming')
        OR (p.id IS NULL AND st.code <> 'error')
        OR COALESCE(sr.code = 'tool_use', false)) AS "is_working!"
  FROM requests.requests r
  JOIN requests.statuses st ON st.id = r.status_id
  LEFT JOIN responses.responses p ON p.request_id = r.id
  LEFT JOIN responses.stop_reasons sr ON sr.id = p.stop_reason_id
 WHERE r.session_id = $1
   AND r.turn_origin_id IN (1, 6)
   AND r.claude_code_agent_id IS NULL
 ORDER BY r.created_at DESC, r.id DESC
 LIMIT 1
