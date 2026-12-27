SELECT called.id, called.session_id, called.request_id, called.turn_id, called.agent_instance_id, called.tool_name,
       called.requested_at,
       left(coalesce(called.input->>'command', called.input->>'task_id', called.input->>'bash_id', ''), 6000) AS command,
       coalesce(called.file_path, '') AS file_path, called.failed, called.answered_at,
       CASE WHEN length(shown.whole) <= 3200 THEN shown.whole
            ELSE left(shown.whole, 800) || E'\n' || right(shown.whole, 2400) END AS output
  FROM (
       SELECT u.id, u.session_id, u.request_id, u.ord, u.tool_name, u.input, u.file_path,
              r.operator_turn_id AS turn_id, r.agent_instance_id, r.created_at AS requested_at,
              a.is_error AS failed, a.created_at AS answered_at, a.content, span.answered_since,
              max(a.created_at) OVER (PARTITION BY u.session_id, r.agent_instance_id) AS actor_last_answered_at
         FROM unnest($1::bigint[], $2::timestamptz[], $3::timestamptz[], $4::timestamptz[])
              AS span(session_id, since, until, answered_since)
         JOIN tools.uses u ON u.session_id = span.session_id
                          AND u.created_at >= span.since AND u.created_at < span.until
         JOIN requests.requests r ON r.id = u.request_id
         JOIN requests.turn_origins o ON o.id = r.turn_origin_id
         -- A result counts from the moment it was recorded. One that came after `until` is not there yet: its
         -- call reads as unanswered, and the next window, which looks back, meets it with its answer.
         LEFT JOIN tools.results a ON a.tool_use_id = u.id AND a.created_at < span.until
        WHERE (o.code IN ('primary', 'primary_first')
               OR (o.code IN ('subagent', 'workflow_subagent') AND r.agent_instance_id IS NOT NULL))
          AND (u.tool_name IN ('Bash', 'TaskOutput', 'BashOutput', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit')
               OR (u.tool_name = 'Read' AND u.file_path ~ '\.(output|log)$'))) called
  LEFT JOIN LATERAL (
       SELECT called.content #>> '{}' AS whole
        WHERE called.tool_name NOT IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')
       OFFSET 0) shown ON true
 -- With `answered_since`, an actor with no answer from then on is left out before its outputs are read.
 WHERE called.answered_since IS NULL OR called.actor_last_answered_at >= called.answered_since
 ORDER BY called.session_id, called.agent_instance_id NULLS FIRST, called.request_id, called.ord
