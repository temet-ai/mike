SELECT u.id, u.session_id, u.request_id, r.operator_turn_id AS turn_id, r.agent_instance_id, u.tool_name,
       r.created_at AS requested_at,
       left(coalesce(u.input->>'command', u.input->>'task_id', u.input->>'bash_id', ''), 6000) AS command,
       coalesce(u.file_path, '') AS file_path, a.is_error AS failed, a.created_at AS answered_at,
       CASE WHEN length(shown.whole) <= 3200 THEN shown.whole
            ELSE left(shown.whole, 800) || E'\n' || right(shown.whole, 2400) END AS output
  FROM unnest($1::bigint[], $2::timestamptz[], $3::timestamptz[]) AS span(session_id, since, until)
  JOIN tools.uses u ON u.session_id = span.session_id
                   AND u.created_at >= span.since AND u.created_at < span.until
  JOIN requests.requests r ON r.id = u.request_id
  JOIN requests.turn_origins o ON o.id = r.turn_origin_id
  -- A result counts from the moment it was recorded. One that came after `until` is not there yet: its
  -- call reads as unanswered, and the next window, which looks back, meets it with its answer.
  LEFT JOIN tools.results a ON a.tool_use_id = u.id AND a.created_at < span.until
  LEFT JOIN LATERAL (
       SELECT a.content #>> '{}' AS whole
        WHERE u.tool_name NOT IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')
       OFFSET 0) shown ON true
 WHERE (o.code IN ('primary', 'primary_first')
        OR (o.code IN ('subagent', 'workflow_subagent') AND r.agent_instance_id IS NOT NULL))
   AND (u.tool_name IN ('Bash', 'TaskOutput', 'BashOutput', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit')
        OR (u.tool_name = 'Read' AND u.file_path ~ '\.(output|log)$'))
 ORDER BY u.session_id, r.agent_instance_id NULLS FIRST, u.request_id, u.ord
