-- Takes the agents' requests that came after the first cut ($2) off the turn that was cut ($1), so
-- that the live inheritance rule can give each the turn of the call that started its agent.
UPDATE requests.requests r
   SET operator_turn_id = NULL
  FROM unnest($1::bigint[], $2::bigint[]) AS p(from_turn_id, first_cut_id),
       requests.turn_origins o
 WHERE r.operator_turn_id = p.from_turn_id
   AND r.id > p.first_cut_id
   AND o.id = r.turn_origin_id
   AND (o.code IN ('subagent', 'workflow_subagent') OR r.claude_code_agent_id IS NOT NULL)
RETURNING r.id AS "request_id!", old.operator_turn_id AS "from_turn_id!"
