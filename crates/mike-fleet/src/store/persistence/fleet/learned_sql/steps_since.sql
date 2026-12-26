WITH steps AS MATERIALIZED (
    SELECT e.request_id, e.run_id, e.seat, e.session_id, e.trigger, e.created_at
      FROM launch.request_efforts e
     WHERE e.created_at >= $1
       AND e.trigger = ANY ('{tool_result,mail,operator,wakeup}'::text[])
       AND e.decided_by IS DISTINCT FROM 'tools'
),
used AS MATERIALIZED (
    SELECT s.request_id,
           string_agg(u.tool_name || ': ' || left(COALESCE(u.input ->> 'command', u.input ->> 'file_path',
                                                           u.input ->> 'pattern', ''), 120),
                      E'\n' ORDER BY u.id) AS tools,
           min(u.created_at) AS began_at,
           max(r.created_at) AS ended_at,
           array_agg(DISTINCT u.file_path)
               FILTER (WHERE u.tool_name IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')) AS edited,
           bool_and(u.tool_name IN ('Monitor', 'mcp__mike__wait_for')
                    OR (u.tool_name = 'Bash' AND u.input ->> 'command' ~ '\m(sleep|wait) *[0-9$]')) AS only_waits
      FROM steps s
      JOIN tools.uses u ON u.request_id = s.request_id
      LEFT JOIN tools.results r ON r.tool_use_id = u.id
     GROUP BY s.request_id
),
landed AS (
    SELECT DISTINCT ON (s.request_id) s.request_id, e.id, e.at
      FROM steps s
      JOIN used u ON u.request_id = s.request_id AND u.edited IS NOT NULL
      JOIN workspace.change_events e
        ON e.kind = 'commit'
       AND e.session_id = s.session_id
       AND e.at > u.began_at
       AND e.at < u.began_at + interval '6 hours'
     CROSS JOIN LATERAL unnest(e.paths) AS p(path)
     CROSS JOIN LATERAL unnest(u.edited) AS f(file)
     WHERE right(f.file, length(p.path) + 1) = '/' || p.path
     ORDER BY s.request_id, e.at
),
released AS (
    SELECT DISTINCT ON (s.request_id) s.request_id, t.id, t.finished_at
      FROM steps s
      JOIN used u ON u.request_id = s.request_id AND u.only_waits
      JOIN launch.tree_checks t
        ON split_part(t.run_id, '#', 1) = s.run_id
       AND s.seat = ANY (t.askers)
       AND t.started_at < u.began_at
       AND t.finished_at BETWEEN u.began_at AND u.ended_at + interval '5 seconds'
     ORDER BY s.request_id, t.finished_at DESC
)
SELECT s.request_id AS "request_id!",
       s.run_id AS "run_id!",
       s.seat AS "seat!",
       s.session_id AS "session_id!",
       s.trigger AS "trigger!",
       left(q.human_prompt, 800) AS "prompt!",
       q.created_at AS "created_at!",
       u.tools AS "tools!",
       extract(epoch FROM u.ended_at - u.began_at)::bigint AS "seconds?",
       EXISTS (SELECT 1 FROM launch.tree_checks c
                WHERE split_part(c.run_id, '#', 1) = s.run_id
                  AND s.seat = ANY (c.askers)
                  AND c.started_at <= q.created_at
                  AND (c.finished_at IS NULL OR c.finished_at > q.created_at)) AS "own_check_running!",
       l.id AS "commit_event?",
       l.at AS "committed_at?",
       w.id AS "awaited_check?",
       w.finished_at AS "check_ended_at?"
  FROM steps s
  JOIN used u ON u.request_id = s.request_id
  JOIN requests.requests q ON q.id = s.request_id
  LEFT JOIN landed l ON l.request_id = s.request_id
  LEFT JOIN released w ON w.request_id = s.request_id
 WHERE l.id IS NOT NULL
    OR w.id IS NOT NULL
 ORDER BY s.request_id
