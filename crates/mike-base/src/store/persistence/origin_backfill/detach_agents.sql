-- The agents' requests after the first one moved ($2) in each session ($1) that hang on a turn the
-- repair changed ($3) or on none. Those on a turn are taken off it, so that the live inheritance
-- rule can give each the turn of the call that started its agent.
WITH agents AS MATERIALIZED (
    SELECT r.id AS request_id, r.operator_turn_id AS from_turn_id
      FROM unnest($1::bigint[], $2::bigint[]) AS p(session_id, first_moved_id)
      JOIN requests.requests r ON r.session_id = p.session_id AND r.id > p.first_moved_id
      JOIN requests.turn_origins o ON o.id = r.turn_origin_id
     WHERE (o.code IN ('subagent', 'workflow_subagent') OR r.claude_code_agent_id IS NOT NULL)
       AND (r.operator_turn_id IS NULL OR r.operator_turn_id = ANY($3::bigint[]))
), detached AS (
    UPDATE requests.requests r
       SET operator_turn_id = NULL
      FROM agents a
     WHERE r.id = a.request_id
       AND a.from_turn_id IS NOT NULL
)
SELECT request_id AS "request_id!", from_turn_id AS "from_turn_id?" FROM agents
