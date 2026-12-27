WITH shells AS MATERIALIZED (
    SELECT u.id,
           u.session_id,
           u.wire_tool_use_id,
           place.cwd,
           coalesce(b0.arrived_at, rs.completed_at, u.created_at) AS started,
           r.created_at AS returned,
           b.task,
           b.backgrounded,
           u.input->>'command' AS command,
           least(
               CASE WHEN u.input->>'timeout' ~ '^[0-9]{1,9}$'
                    THEN (u.input->>'timeout')::bigint
                    ELSE 120000 END,
               600000
           ) AS timeout_ms,
           coalesce(strpos(replace(u.input->>'command', $1 || '/.claude/worktrees/', ''), $1) > 0
            OR (starts_with($1, place.cwd || '/')
                AND strpos(u.input->>'command', substr($1, length(place.cwd) + 2)) > 0), false) AS names_checkout
      FROM tools.uses u
      JOIN sessions.sessions s ON s.id = u.session_id
      LEFT JOIN unnest($4::bigint[], $5::text[]) AS recorded(session_id, cwd) ON recorded.session_id = u.session_id
      CROSS JOIN LATERAL (
          SELECT coalesce(recorded.cwd, CASE WHEN $6 THEN s.cwd END) AS cwd
      ) place
      LEFT JOIN responses.responses rs ON rs.request_id = u.request_id
      LEFT JOIN responses.stream_blocks b0 ON b0.request_id = u.request_id AND b0.wire_tool_use_id = u.wire_tool_use_id
      LEFT JOIN tools.results r ON r.tool_use_id = u.id
      CROSS JOIN LATERAL (
          SELECT t.task, t.task IS NOT NULL AS backgrounded
            FROM (SELECT substring(left(r.content::text, 300)
                                   FROM '^"Command [^\n]{0,80}?background (?:with ID: |\(ID: )([a-z0-9]+)') AS task) t
      ) b
     WHERE u.tool_name = 'Bash'
       AND u.created_at >= $2::timestamptz - interval '1 hour'
       AND u.created_at <= $3
       AND s.cwd IS NOT NULL
       AND (place.cwd = $1
            OR starts_with(place.cwd, $1 || '/')
            OR strpos(u.input->>'command', $1) > 0
            OR (starts_with($1, place.cwd || '/')
                AND strpos(u.input->>'command', substr($1, length(place.cwd) + 2)) > 0))
       AND coalesce(b0.arrived_at, rs.completed_at, u.created_at) <= $3
       AND (r.created_at IS NULL OR r.created_at >= $2 OR b.backgrounded)
),
notices AS MATERIALIZED (
    SELECT q.session_id, q.created_at, q.last_user_message
      FROM (SELECT session_id, min(returned) AS since
              FROM shells
             WHERE backgrounded
             GROUP BY session_id) waiting
      JOIN requests.requests q ON q.session_id = waiting.session_id AND q.created_at > waiting.since
     WHERE strpos(q.last_user_message, '<tool-use-id>') > 0
        OR strpos(q.last_user_message, '<task-id>') > 0
),
told AS (
    SELECT c.id, min(n.created_at) AS at
      FROM shells c
      JOIN notices n ON n.session_id = c.session_id AND n.created_at > c.returned
     WHERE c.backgrounded
       AND (strpos(n.last_user_message, '<tool-use-id>' || c.wire_tool_use_id) > 0
            OR strpos(n.last_user_message, '<task-id>' || c.task || '</task-id>') > 0)
     GROUP BY c.id
),
calls AS (
    SELECT c.id, c.session_id, c.cwd, c.started, c.backgrounded, c.command, c.timeout_ms, c.names_checkout,
           CASE WHEN c.backgrounded THEN t.at ELSE c.returned END AS finished
      FROM shells c
      LEFT JOIN told t ON t.id = c.id
),
overdue AS (
    SELECT c.id, c.session_id, c.started
      FROM calls c
     WHERE c.finished IS NULL
       AND NOT c.backgrounded
       AND c.started + c.timeout_ms * interval '1 millisecond' < $3
),
alive AS (
    SELECT DISTINCT o.id
      FROM overdue o
      JOIN requests.requests q ON q.session_id = o.session_id
     WHERE q.created_at > o.started
       AND q.created_at >= $3::timestamptz - interval '5 minutes'
       AND q.created_at <= $3
)
SELECT c.session_id,
       c.id AS "tool_use_id!",
       c.started AS "started!",
       c.finished AS "finished?",
       c.names_checkout AS "names_checkout!",
       c.command AS "command?",
       c.cwd AS "cwd?"
  FROM calls c
  LEFT JOIN overdue o ON o.id = c.id
  LEFT JOIN alive a ON a.id = c.id
 WHERE (o.id IS NULL OR a.id IS NOT NULL)
   AND (c.finished IS NULL OR c.finished >= $2)
   AND (c.finished IS NOT NULL OR NOT c.backgrounded OR c.names_checkout)
 ORDER BY 2, 1
