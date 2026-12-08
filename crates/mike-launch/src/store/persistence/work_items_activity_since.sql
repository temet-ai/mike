WITH k AS (
    SELECT * FROM unnest($1::bigint[], $2::timestamptz[]) AS k(session_id, after)
)
SELECT r.session_id AS "session_id!",
       r.claude_code_agent_id AS "agent_id?",
       max(r.created_at) AS "last_request_at!",
       max(u.created_at) AS "last_edit_at?"
  FROM k
  JOIN requests.requests r
    ON r.session_id = k.session_id AND r.created_at > k.after
  LEFT JOIN tools.uses u
    ON u.request_id = r.id
   AND r.claude_code_agent_id IS NOT NULL
   AND u.tool_name IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')
 GROUP BY r.session_id, r.claude_code_agent_id
