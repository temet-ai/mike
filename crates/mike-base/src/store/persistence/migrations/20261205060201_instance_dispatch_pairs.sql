-- An Agent dispatch pairs with the agent instance its worker ran as (temet-ai/mike#636): the
-- dispatch's worker_producer_id, read from the Agent tool result, equals the
-- claude_code_agent_id of the instance's first request. Pairing by row order put every
-- instance of session 8a1cfd5c one dispatch off. When one agent id has several instances in a
-- session the oldest pairs, as the capture path reuses the oldest.
CREATE OR REPLACE VIEW agents.instance_dispatch_pairs AS
SELECT DISTINCT ON (u.session_id, d.id)
       u.session_id,
       d.id AS dispatch_id,
       d.agent_id,
       i.id AS instance_id
  FROM agents.dispatches d
  JOIN tools.uses u ON u.id = d.tool_use_id
  JOIN agents.instances i ON i.session_id = u.session_id
  JOIN requests.requests first_request ON first_request.id = i.first_request_id
  JOIN requests.turn_origins o ON o.id = first_request.turn_origin_id AND o.code = 'subagent'
 WHERE d.worker_producer_id IS NOT NULL
   AND first_request.claude_code_agent_id = d.worker_producer_id
 ORDER BY u.session_id, d.id, i.id;

COMMENT ON VIEW agents.instance_dispatch_pairs IS 'Each Agent dispatch with the instance whose first request carries the dispatch''s worker_producer_id as claude_code_agent_id; filter by session_id.';
