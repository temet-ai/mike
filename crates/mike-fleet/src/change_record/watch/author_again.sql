-- The tool calls that each of these examples was made from, with the file it is about. $1: examples.
SELECT e.id AS example, c.paths[1] AS path, u.id AS tool_use_id, u.session_id, u.tool_name,
       u.input ->> 'command' AS command, u.created_at AS started
  FROM decisions.learning_examples e
  JOIN workspace.change_events c ON c.id = split_part(split_part(e.item_key, ':', 2), '/', 1)::bigint
 CROSS JOIN LATERAL jsonb_to_recordset(e.origins) AS o(kind text, id text)
  JOIN tools.uses u ON u.id = o.id::bigint
 WHERE e.id = ANY($1)
   AND o.kind = 'tool_use'
   AND c.paths[1] IS NOT NULL
 ORDER BY e.id, u.id
