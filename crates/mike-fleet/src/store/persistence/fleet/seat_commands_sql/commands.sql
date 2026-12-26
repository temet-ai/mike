SELECT w.task_id,
       COALESCE(u.input ->> 'command', w.description, '') AS "command!",
       w.kind = 'agent' AS "is_agent!",
       GREATEST(w.launched_at, again.at) AS "launched_at!",
       w.finished_at
  FROM agents.work_items w
  LEFT JOIN tools.uses u ON u.wire_tool_use_id = w.wire_tool_use_id
  LEFT JOIN LATERAL (
        SELECT max(m.created_at) AS at
          FROM tools.uses m
          JOIN requests.requests q ON q.id = m.request_id
         WHERE w.kind = 'agent'
           AND w.finished_at IS NULL
           AND m.session_id = w.session_id
           AND m.created_at > w.launched_at
           AND m.tool_name = 'SendMessage'
           AND m.input ->> 'to' = w.task_id
           AND q.claude_code_agent_id IS NULL
       ) again ON true
 WHERE w.session_id = $1
   AND (w.kind = 'bash' OR (w.kind = 'agent' AND w.owner_agent_id IS NULL))
 ORDER BY w.launched_at DESC
 LIMIT 200
