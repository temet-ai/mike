-- A request that carries an agent's claude_code_agent_id belongs to the operator turn that
-- started the agent, whatever its turn origin (temet-ai/mike#637). 20261205060302 moved only
-- requests of origin subagent and workflow_subagent. The side calls Claude Code makes for a
-- running agent (agent_label_sidecar, and the agent's web_fetch_sidecar) still took the turn
-- open at their own time, so one agent of session 8a1cfd5c kept its 98 label calls on 14
-- turns. This moves those rows the same two ways:
-- 1. An agent a Workflow script started (no Agent call names it) moves to the turn of the
--    session's first Workflow call made under its claude_code_prompt_id.
-- 2. An agent an Agent call started moves to the turn of the request that made that call,
--    climbing through agents dispatched by agents.
-- On the capture database on 2026-12-05, counted read-only, step 2 moves 10,101
-- agent_label_sidecar requests in 146 sessions (95 had no turn) from 1,098 turns, and 1,862
-- web_fetch_sidecar requests in 26 sessions. 20261205100101 recounts the turns.
SET LOCAL lock_timeout = '5s';
SET LOCAL jit = off;

WITH launches AS MATERIALIZED (
    SELECT DISTINCT ON (u.session_id, caller.claude_code_prompt_id)
           u.session_id, caller.claude_code_prompt_id AS prompt_id, caller.operator_turn_id AS turn_id
      FROM tools.uses u
      JOIN requests.requests caller ON caller.id = u.request_id
     WHERE u.tool_name = 'Workflow'
       AND caller.claude_code_prompt_id IS NOT NULL
     ORDER BY u.session_id, caller.claude_code_prompt_id, u.id
), named AS MATERIALIZED (
    SELECT DISTINCT u.session_id, d.worker_producer_id AS agent_key
      FROM agents.dispatches d
      JOIN tools.uses u ON u.id = d.tool_use_id
     WHERE d.worker_producer_id IS NOT NULL
)
UPDATE requests.requests r
   SET operator_turn_id = l.turn_id
  FROM launches l, requests.turn_origins o
 WHERE r.session_id = l.session_id
   AND r.claude_code_prompt_id = l.prompt_id
   AND r.claude_code_agent_id IS NOT NULL
   AND o.id = r.turn_origin_id
   AND o.code NOT IN ('subagent', 'workflow_subagent')
   AND l.turn_id IS NOT NULL
   AND r.operator_turn_id IS DISTINCT FROM l.turn_id
   AND NOT EXISTS (
       SELECT 1 FROM named n
        WHERE n.session_id = r.session_id AND n.agent_key = r.claude_code_agent_id
   );

WITH RECURSIVE links AS MATERIALIZED (
    SELECT u.session_id, d.worker_producer_id AS agent_key, u.request_id AS parent_request_id
      FROM agents.dispatches d
      JOIN tools.uses u ON u.id = d.tool_use_id
     WHERE d.worker_producer_id IS NOT NULL
), climb AS (
    SELECT l.session_id, l.agent_key, l.parent_request_id AS at_request, 0 AS depth
      FROM links l
    UNION ALL
    SELECT c.session_id, c.agent_key, l.parent_request_id, c.depth + 1
      FROM climb c
      JOIN requests.requests worker ON worker.id = c.at_request
      JOIN requests.turn_origins o ON o.id = worker.turn_origin_id AND o.code = 'subagent'
      JOIN links l ON l.session_id = worker.session_id AND l.agent_key = worker.claude_code_agent_id
     WHERE c.depth < 16
), roots AS (
    SELECT c.session_id, c.agent_key, min(root.operator_turn_id) AS turn_id
      FROM climb c
      JOIN requests.requests root ON root.id = c.at_request
      JOIN requests.turn_origins o ON o.id = root.turn_origin_id
     WHERE root.operator_turn_id IS NOT NULL
       AND (o.code NOT IN ('subagent', 'workflow_subagent')
            OR root.claude_code_agent_id IS NULL
            OR EXISTS (
                SELECT 1
                  FROM tools.uses wu
                  JOIN requests.requests caller ON caller.id = wu.request_id
                 WHERE wu.tool_name = 'Workflow'
                   AND wu.session_id = root.session_id
                   AND caller.claude_code_prompt_id = root.claude_code_prompt_id
            ))
     GROUP BY c.session_id, c.agent_key
    HAVING count(DISTINCT root.operator_turn_id) = 1
)
UPDATE requests.requests r
   SET operator_turn_id = roots.turn_id
  FROM roots, requests.turn_origins o
 WHERE r.session_id = roots.session_id
   AND r.claude_code_agent_id = roots.agent_key
   AND o.id = r.turn_origin_id
   AND o.code NOT IN ('subagent', 'workflow_subagent')
   AND r.operator_turn_id IS DISTINCT FROM roots.turn_id;
