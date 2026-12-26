SELECT w.task_id,
       COALESCE(u.input ->> 'command', '') AS "command!",
       w.launched_at,
       w.finished_at
  FROM agents.work_items w
  LEFT JOIN tools.uses u ON u.wire_tool_use_id = w.wire_tool_use_id
 WHERE w.session_id = $1
   AND w.kind = 'bash'
 ORDER BY w.launched_at DESC
 LIMIT 200
