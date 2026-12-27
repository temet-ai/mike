-- The tool calls that could be an action a lesson or card names, by the agent of each span: before it
-- in the same session, during its turns, and, where the span says until when, after them. wanted is the
-- end of a tool's name or a part of a shell command.
-- earlier_in_turn counts work that succeeded by the first request carrying the item,
-- even if the first request that got through came later.
-- did: the pushes and commits that the call is proven to have made (decisions.proven_git_moves), asked for with the
-- words push and commit. A script that pushes is such a call though its command does not say so. event_id is the
-- newest of them.
WITH spans AS MATERIALIZED (
    SELECT s.*, asked.wanted
      FROM jsonb_to_recordset($1::jsonb) AS s(
           key bigint, session_id bigint, request_id bigint, agent text, turns bigint[],
           until timestamptz, carrier_id bigint, carrier_turn bigint)
      JOIN (SELECT a.key, array_agg(a.wanted) AS wanted
              FROM unnest($2::bigint[], $3::text[]) AS a(key, wanted)
             GROUP BY a.key) asked ON asked.key = s.key
),
moved AS MATERIALIZED (
    SELECT s.key, m.tool_use_id, array_agg(DISTINCT m.kind) AS did, max(m.event_id) AS event_id
      FROM spans s
      JOIN decisions.proven_git_moves m ON m.session_id = s.session_id AND m.kind = ANY (s.wanted)
     GROUP BY s.key, m.tool_use_id
),
called AS MATERIALIZED (
    SELECT s.key, u.id AS use_id, u.request_id, u.session_id, u.created_at, u.tool_name,
           s.carrier_id, s.carrier_turn, q.operator_turn_id,
           u.input ->> 'command' AS command, btrim(u.input ->> 'slug') AS slug,
           CASE WHEN u.request_id < s.request_id THEN 'before'
                WHEN q.operator_turn_id = ANY (s.turns) THEN 'during'
                ELSE 'after' END AS phase, moved.did, moved.event_id
      FROM spans s
      JOIN tools.uses u ON u.session_id = s.session_id
      JOIN requests.requests q ON q.id = u.request_id
      LEFT JOIN moved ON moved.key = s.key AND moved.tool_use_id = u.id
     WHERE (u.request_id < s.request_id OR q.operator_turn_id = ANY (s.turns)
            OR u.created_at < s.until)
       AND q.claude_code_agent_id IS NOT DISTINCT FROM s.agent
       AND (moved.tool_use_id IS NOT NULL
            OR EXISTS (SELECT 1 FROM unnest(s.wanted) w(wanted)
                        WHERE right(u.tool_name, length(w.wanted)) = w.wanted
                           OR strpos(u.input ->> 'command', w.wanted) > 0))
)
SELECT DISTINCT ON (c.key, c.use_id)
       c.key, c.use_id, c.request_id, c.created_at AS at, c.tool_name AS tool, c.command, c.slug,
       coalesce(c.operator_turn_id = c.carrier_turn AND c.request_id < c.carrier_id
           AND res.request_id <= c.carrier_id AND res.is_error IS FALSE, false) AS earlier_in_turn,
       res.is_error AS failed, c.phase, coalesce(c.did, '{}') AS did, c.event_id
  FROM called c
  LEFT JOIN tools.results res ON res.session_id = c.session_id AND res.tool_use_id = c.use_id
 ORDER BY c.key, c.use_id, res.id
