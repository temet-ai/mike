WITH turns AS (
    SELECT t.id, t.start_request_id, t.created_at, t.closed_at, t.opened_by,
           COALESCE(t.user_prompt, '') AS prompt,
           COALESCE(array_length(t.files_touched, 1), 0)::int AS files_touched
      FROM memory.operator_turns t
     WHERE t.session_id = $1
       AND t.created_at <= $2
),
closings AS MATERIALIZED (
    SELECT c.turn_id, c.answer
      FROM memory.turn_closings(ARRAY(SELECT id FROM turns WHERE closed_at <= $2)) c
),
uses AS (
    SELECT r.operator_turn_id AS turn_id, u.id AS use_id, u.tool_name,
           u.input ->> 'command' AS command,
           EXISTS (SELECT 1
                     FROM tools.results x
                    WHERE x.tool_use_id = u.id
                      AND x.is_error
                      AND x.created_at <= $2) AS errored
      FROM tools.uses u
      JOIN requests.requests r ON r.id = u.request_id
      JOIN turns t ON t.id = r.operator_turn_id
     WHERE u.session_id = $1
       AND u.created_at <= $2
),
per_tool AS (
    SELECT turn_id, tool_name, count(*)::int AS n,
           count(*) FILTER (WHERE errored)::int AS errors
      FROM uses
     GROUP BY turn_id, tool_name
),
tool_summary AS (
    SELECT turn_id,
           array_agg(tool_name ORDER BY n DESC, tool_name) AS names,
           array_agg(n ORDER BY n DESC, tool_name) AS counts,
           sum(errors)::int AS errors
      FROM per_tool
     GROUP BY turn_id
),
commits AS (
    SELECT turn_id, count(*)::int AS n,
           (array_agg(left(command, 160) ORDER BY use_id))[1:3] AS commands
      FROM uses
     WHERE tool_name = 'Bash'
       AND command ~ '\mgit\s+(-C\s+\S+\s+)?commit\M'
     GROUP BY turn_id
),
pushes AS (
    SELECT turn_id, count(*)::int AS n,
           (array_agg(left(command, 160) ORDER BY use_id))[1:3] AS commands
      FROM uses
     WHERE tool_name = 'Bash'
       AND command ~ '\mgit\s+(-C\s+\S+\s+)?push\M'
     GROUP BY turn_id
)
SELECT t.id AS turn_id,
       t.created_at AS opened_at,
       t.opened_by,
       f.prompt_kind,
       t.prompt,
       c.answer AS stop_text,
       f.stop_reason,
       f.aborted,
       f.interrupted,
       f.ended_on,
       f.checks_count,
       f.checks_failed,
       t.files_touched,
       COALESCE(ts.names, '{}'::text[]) AS tool_names,
       COALESCE(ts.counts, '{}'::int[]) AS tool_counts,
       COALESCE(ts.errors, 0) AS tool_errors,
       COALESCE(cm.n, 0) AS commit_count,
       COALESCE(cm.commands, '{}'::text[]) AS commit_commands,
       COALESCE(ps.n, 0) AS push_count,
       COALESCE(ps.commands, '{}'::text[]) AS push_commands
  FROM turns t
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND t.closed_at <= $2
  LEFT JOIN closings c ON c.turn_id = t.id
  LEFT JOIN tool_summary ts ON ts.turn_id = t.id
  LEFT JOIN commits cm ON cm.turn_id = t.id
  LEFT JOIN pushes ps ON ps.turn_id = t.id
 ORDER BY t.start_request_id, t.id
