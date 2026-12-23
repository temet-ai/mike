-- Gives each new turn ($1) the main-lane and side requests between its start and the next turn's
-- ($3): those that hung on the turn it is cut from ($2), and main-lane ones that had no turn.
-- Requests of agents follow their dispatch, in detach_agents.sql.
UPDATE requests.requests r
   SET operator_turn_id = t.id
  FROM unnest($1::bigint[], $2::bigint[], $3::bigint[]) AS p(turn_id, from_turn_id, next_start_id)
  JOIN memory.operator_turns t ON t.id = p.turn_id,
       requests.turn_origins o
 WHERE r.session_id = t.session_id
   AND r.id >= t.start_request_id
   AND (p.next_start_id IS NULL OR r.id < p.next_start_id)
   AND o.id = r.turn_origin_id
   AND o.code NOT IN ('subagent', 'workflow_subagent')
   AND r.claude_code_agent_id IS NULL
   AND (r.operator_turn_id = p.from_turn_id
        OR (r.operator_turn_id IS NULL AND o.code IN ('primary', 'primary_first')))
