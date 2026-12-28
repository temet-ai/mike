SELECT r.created_at AS at,
       (st.code IN ('pending', 'streaming')
        OR (p.id IS NULL AND st.code <> 'error')
        OR COALESCE(sr.code = 'tool_use', false)) AS "is_working!",
       (COALESCE(p.response_status >= 400, false)
        OR (st.code = 'error'
            AND NOT EXISTS (
                SELECT 1 FROM requests.errors e
                 WHERE e.request_id = r.id
                   AND e.message IN ('client cancelled', 'stream aborted')))) AS "has_failed!",
       COALESCE(p.completed_at, r.completed_at, r.created_at) AS "ended_at!",
       (SELECT q.created_at
          FROM requests.requests q
          JOIN requests.statuses done ON done.id = q.status_id AND done.code = 'complete'
          JOIN responses.responses a ON a.request_id = q.id AND a.response_status < 400
         WHERE q.session_id = $1
           AND q.turn_origin_id IN (1, 6)
           AND q.claude_code_agent_id IS NULL
         ORDER BY q.created_at DESC, q.id DESC
         LIMIT 1) AS answered_at,
       (SELECT CASE WHEN NOT EXISTS (
                        SELECT 1 FROM tools.results o WHERE o.tool_use_id = u.id)
                    THEN u.created_at END
          FROM (SELECT t.id, t.request_id, t.created_at, t.ord
                  FROM tools.uses t
                 WHERE t.session_id = $1
                 ORDER BY t.created_at DESC, t.ord DESC
                 LIMIT 500) u
          JOIN requests.requests c ON c.id = u.request_id
          JOIN requests.statuses cs ON cs.id = c.status_id AND cs.code = 'complete'
         WHERE c.turn_origin_id IN (1, 6)
           AND c.claude_code_agent_id IS NULL
         ORDER BY u.created_at DESC, u.ord DESC
         LIMIT 1) AS open_call_at
  FROM requests.requests r
  JOIN requests.statuses st ON st.id = r.status_id
  LEFT JOIN responses.responses p ON p.request_id = r.id
  LEFT JOIN responses.stop_reasons sr ON sr.id = p.stop_reason_id
 WHERE r.session_id = $1
   AND r.turn_origin_id IN (1, 6)
   AND r.claude_code_agent_id IS NULL
 ORDER BY r.created_at DESC, r.id DESC
 LIMIT 1
