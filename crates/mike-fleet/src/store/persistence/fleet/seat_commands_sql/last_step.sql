SELECT r.created_at AS at,
       COALESCE(sr.code = 'tool_use', false) AS "calls_a_tool!"
  FROM requests.requests r
  LEFT JOIN responses.responses p ON p.request_id = r.id
  LEFT JOIN responses.stop_reasons sr ON sr.id = p.stop_reason_id
 WHERE r.session_id = $1
 ORDER BY r.created_at DESC, r.id DESC
 LIMIT 1
