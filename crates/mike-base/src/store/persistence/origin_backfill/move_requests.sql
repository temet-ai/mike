-- Gives each request of the main session its turn by its place in the session: those between a new
-- turn's start ($1) and the next turn's ($2), and every re-labelled one ($3). A side request that
-- had no turn stays without one. Agents' requests follow their dispatch, in detach_agents.sql.
WITH placed AS (
    SELECT r.id AS request_id, t.id AS turn_id
      FROM unnest($1::bigint[], $2::bigint[]) AS p(turn_id, next_start_id)
      JOIN memory.operator_turns t ON t.id = p.turn_id
      JOIN requests.requests r ON r.session_id = t.session_id
                              AND r.id >= t.start_request_id
                              AND (p.next_start_id IS NULL OR r.id < p.next_start_id)
    UNION
    SELECT r.id, newest.id
      FROM requests.requests r
     CROSS JOIN LATERAL (
           SELECT t.id
             FROM memory.operator_turns t
            WHERE t.session_id = r.session_id AND t.start_request_id <= r.id
              AND t.opened_by IS DISTINCT FROM 'agent'
            ORDER BY t.start_request_id DESC
            LIMIT 1
     ) newest
     WHERE r.id = ANY($3::bigint[])
)
UPDATE requests.requests r
   SET operator_turn_id = placed.turn_id
  FROM placed, requests.turn_origins o
 WHERE r.id = placed.request_id
   AND o.id = r.turn_origin_id
   AND o.code NOT IN ('subagent', 'workflow_subagent')
   AND r.claude_code_agent_id IS NULL
   AND r.operator_turn_id IS DISTINCT FROM placed.turn_id
   AND (r.operator_turn_id IS NOT NULL OR o.code IN ('primary', 'primary_first'))
RETURNING r.id AS "request_id!", r.session_id AS "session_id!", old.operator_turn_id AS "from_turn_id?"
