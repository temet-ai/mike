WITH wanted AS (
    SELECT t.id AS turn_id, t.session_id, t.created_at, t.closed_at
      FROM memory.operator_turns t
     WHERE t.id = ANY($1) AND t.closed_at IS NOT NULL
), made AS (
    SELECT w.turn_id, w.closed_at, u.id AS use_id, u.request_id, u.ord, u.session_id, u.tool_name,
           u.file_path, u.input ->> 'command' AS command,
           CASE WHEN u.tool_name = 'exec' THEN u.input ->> 'input' END AS script
      FROM wanted w
      JOIN requests.requests q ON q.operator_turn_id = w.turn_id
      JOIN tools.uses u ON u.request_id = q.id AND u.created_at <= w.closed_at
     WHERE q.claude_code_agent_id IS NULL
), named AS (
    SELECT w.turn_id, m.use_id, array_agg(c.id ORDER BY c.id) AS commit_events
      FROM wanted w
      JOIN workspace.change_events c
        ON c.session_id = w.session_id AND c.kind = 'commit'
       AND c.at BETWEEN w.created_at AND w.closed_at
      JOIN made m
        ON m.turn_id = w.turn_id AND m.session_id = c.session_id
       AND m.use_id = (c.detail ->> 'named_by_tool_use_id')::bigint
     WHERE c.detail ? 'named_by_tool_use_id'
     GROUP BY w.turn_id, m.use_id
)
SELECT m.turn_id, m.use_id, m.tool_name, m.file_path, m.command, m.script, r.is_error,
       said.body AS result_text,
       coalesce(n.commit_events, '{}') AS commit_events
  FROM made m
  LEFT JOIN tools.results r ON r.tool_use_id = m.use_id AND r.created_at <= m.closed_at
  LEFT JOIN LATERAL (
       SELECT CASE WHEN jsonb_typeof(r.content) = 'string' THEN r.content #>> '{}'
                   WHEN jsonb_typeof(r.content) = 'array'
                   THEN (SELECT string_agg(block ->> 'text', E'\n')
                           FROM jsonb_array_elements(r.content) block)
              END AS body
        WHERE m.command IS NOT NULL OR m.script IS NOT NULL
  ) said ON true
  LEFT JOIN named n ON n.turn_id = m.turn_id AND n.use_id = m.use_id
 ORDER BY m.turn_id, m.request_id, m.ord
