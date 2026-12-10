-- The turn a subagent request inherits, from the request's facts before its row exists (#752).
-- It follows attribute.sql: the request's parents are found through the same branches as
-- memory.request_dispatch_parents that stay inside its own session, then up the ancestry of
-- rows already written. $1 session, $2 agent instance, $3 Claude Code agent id, $4 Claude Code
-- prompt id, $5 whether the origin is a subagent one, $6 created_at, $7 the request's id.
WITH RECURSIVE own_parents AS MATERIALIZED (
    SELECT u.request_id AS parent_request_id
    FROM agents.instances i
    JOIN agents.dispatches d ON d.id = i.dispatch_id
    JOIN tools.uses u ON u.id = d.tool_use_id
    JOIN requests.requests parent ON parent.id = u.request_id
    WHERE i.id = $2::bigint AND parent.session_id = $1::bigint
    UNION ALL
    SELECT u.request_id
    FROM agents.dispatches d
    JOIN tools.uses u ON u.id = d.tool_use_id
    JOIN requests.requests parent ON parent.id = u.request_id
    WHERE $3::text IS NOT NULL
      AND d.worker_producer_id = $3::text
      AND parent.session_id = $1::bigint
    UNION ALL
    SELECT launch.request_id
    FROM (
        SELECT u.request_id
        FROM tools.uses u
        JOIN requests.requests caller ON caller.id = u.request_id
        WHERE $5::bool
          AND $3::text IS NOT NULL
          AND u.tool_name = 'Workflow'
          AND u.session_id = $1::bigint
          AND caller.claude_code_prompt_id = $4::text
        ORDER BY u.id
        LIMIT 1
    ) launch
    WHERE NOT EXISTS (
        SELECT 1 FROM agents.dispatches d
        JOIN tools.uses du ON du.id = d.tool_use_id
        WHERE du.session_id = $1::bigint AND d.worker_producer_id = $3::text
    )
), parents AS NOT MATERIALIZED (
    SELECT p.request_id, p.parent_request_id
    FROM memory.request_dispatch_parents p
    JOIN requests.requests child ON child.id = p.request_id
    JOIN requests.requests parent ON parent.id = p.parent_request_id
    WHERE parent.session_id = child.session_id
), ancestry AS (
    SELECT own.parent_request_id AS ancestor_id
    FROM (
        SELECT min(parent_request_id) AS parent_request_id FROM own_parents
        HAVING count(DISTINCT parent_request_id) = 1
    ) own
    UNION
    SELECT p.parent_request_id
    FROM ancestry a
    JOIN LATERAL (
        SELECT min(parent_request_id) AS parent_request_id
        FROM parents WHERE request_id = a.ancestor_id
        HAVING count(DISTINCT parent_request_id) = 1
    ) p ON true
), temporal AS (
    SELECT DISTINCT ON (r.id) r.id, t.id AS turn_id
    FROM requests.requests r
    JOIN (SELECT DISTINCT ancestor_id FROM ancestry) a ON a.ancestor_id = r.id
    JOIN memory.operator_turns t ON t.session_id = r.session_id
    JOIN requests.requests start ON start.id = t.start_request_id
    CROSS JOIN LATERAL (
        SELECT count(*) AS count FROM parents WHERE request_id = r.id
    ) links
    WHERE r.operator_turn_id IS NULL
      AND r.claude_code_agent_id IS NULL
      AND r.session_id = $1::bigint
      AND (start.created_at, start.id) <= (r.created_at, r.id)
      AND links.count = 0
    ORDER BY r.id, start.created_at DESC, start.id DESC
), own_temporal AS (
    SELECT t.id AS turn_id
    FROM memory.operator_turns t
    JOIN requests.requests start ON start.id = t.start_request_id
    WHERE t.session_id = $1::bigint
      AND $3::text IS NULL
      AND NOT EXISTS (SELECT 1 FROM own_parents)
      AND (start.created_at, start.id) <= ($6::timestamptz, $7::bigint)
    ORDER BY start.created_at DESC, start.id DESC
    LIMIT 1
), choices AS (
    SELECT r.operator_turn_id AS turn_id
    FROM ancestry a
    JOIN requests.requests r ON r.id = a.ancestor_id
    WHERE r.operator_turn_id IS NOT NULL
      AND r.session_id = $1::bigint
    UNION ALL
    SELECT turn_id FROM temporal
    UNION ALL
    SELECT turn_id FROM own_temporal
)
SELECT min(turn_id) AS turn_id FROM choices
HAVING count(DISTINCT turn_id) = 1;
