-- The tool calls that could be an action a lesson or card names, by the agent of each span: before it
-- in the same session, during its turns, and, where the span says until when, after them. wanted is the
-- end of a tool's name or a part of a shell command.
WITH spans AS MATERIALIZED (
    SELECT s.*, asked.wanted
      FROM jsonb_to_recordset($1::jsonb) AS s(
           key bigint, session_id bigint, request_id bigint, agent text, turns bigint[],
           until timestamptz)
      JOIN (SELECT a.key, array_agg(a.wanted) AS wanted
              FROM unnest($2::bigint[], $3::text[]) AS a(key, wanted)
             GROUP BY a.key) asked ON asked.key = s.key
),
called AS MATERIALIZED (
    SELECT s.key, u.id AS use_id, u.request_id, u.session_id, u.created_at, u.tool_name,
           u.input ->> 'command' AS command, btrim(u.input ->> 'slug') AS slug,
           CASE WHEN u.request_id < s.request_id THEN 'before'
                WHEN q.operator_turn_id = ANY (s.turns) THEN 'during'
                ELSE 'after' END AS phase
      FROM spans s
      JOIN tools.uses u ON u.session_id = s.session_id
      JOIN requests.requests q ON q.id = u.request_id
     WHERE (u.request_id < s.request_id OR q.operator_turn_id = ANY (s.turns)
            OR u.created_at < s.until)
       AND q.claude_code_agent_id IS NOT DISTINCT FROM s.agent
       AND EXISTS (SELECT 1 FROM unnest(s.wanted) w(wanted)
                    WHERE right(u.tool_name, length(w.wanted)) = w.wanted
                       OR strpos(u.input ->> 'command', w.wanted) > 0)
)
SELECT DISTINCT ON (c.key, c.use_id)
       c.key, c.use_id, c.request_id, c.created_at AS at, c.tool_name AS tool, c.command, c.slug,
       res.is_error AS failed, c.phase
  FROM called c
  LEFT JOIN tools.results res ON res.session_id = c.session_id AND res.tool_use_id = c.use_id
 ORDER BY c.key, c.use_id, res.id
