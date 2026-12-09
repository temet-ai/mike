-- A worker request's parent is the request that started its agent (temet-ai/mike#637):
-- - an Agent call whose worker_producer_id equals the request's claude_code_agent_id. The
--   view matched it with a path query over request_headers; it now reads the promoted column.
-- - for an agent no Agent call names, the session's first Workflow call made by a request
--   with the same claude_code_prompt_id: Workflow scripts start agents that carry the
--   launching prompt's id for as long as they run.
CREATE OR REPLACE VIEW memory.request_dispatch_parents AS
SELECT r.id AS request_id, u.request_id AS parent_request_id
FROM requests.requests r
JOIN agents.instances i ON i.id = r.agent_instance_id
JOIN agents.dispatches d ON d.id = i.dispatch_id
JOIN tools.uses u ON u.id = d.tool_use_id
UNION ALL
SELECT r.id, u.request_id
FROM agents.instances i
JOIN agents.dispatches d ON d.id = i.dispatch_id
JOIN tools.uses u ON u.id = d.tool_use_id
JOIN requests.requests parent ON parent.id = u.request_id
JOIN requests.requests r ON r.session_id = i.session_id
WHERE i.session_id <> parent.session_id
UNION ALL
SELECT r.id, u.request_id
FROM agents.dispatches d
JOIN tools.uses u ON u.id = d.tool_use_id
JOIN requests.requests parent ON parent.id = u.request_id
JOIN requests.requests r ON r.session_id = parent.session_id
                         AND r.claude_code_agent_id = d.worker_producer_id
WHERE d.worker_producer_id IS NOT NULL
UNION ALL
SELECT r.id, launch.request_id
FROM requests.requests r
JOIN requests.turn_origins o ON o.id = r.turn_origin_id AND o.code IN ('subagent', 'workflow_subagent')
CROSS JOIN LATERAL (
    SELECT u.request_id
    FROM tools.uses u
    JOIN requests.requests caller ON caller.id = u.request_id
    WHERE u.tool_name = 'Workflow'
      AND u.session_id = r.session_id
      AND caller.claude_code_prompt_id = r.claude_code_prompt_id
    ORDER BY u.id
    LIMIT 1
) launch
WHERE r.claude_code_agent_id IS NOT NULL
  AND NOT EXISTS (
      SELECT 1
      FROM agents.dispatches d
      JOIN tools.uses du ON du.id = d.tool_use_id
      WHERE du.session_id = r.session_id
        AND d.worker_producer_id = r.claude_code_agent_id
  )
UNION ALL
SELECT r.id, spawn.request_id
FROM (
    SELECT u.request_id, result.content
    FROM tools.uses u JOIN tools.results result ON result.tool_use_id = u.id AND NOT result.is_error
    WHERE u.tool_name IN ('spawn_session', 'mcp__mike__spawn_session')
) spawn
-- Captured MCP results may be structured objects, JSON strings or text blocks.
CROSS JOIN LATERAL jsonb_array_elements(
    CASE WHEN jsonb_typeof(spawn.content) = 'array' THEN spawn.content
         ELSE jsonb_build_array(spawn.content) END
) block(value)
CROSS JOIN LATERAL (
    SELECT CASE
        WHEN block.value->>'type' = 'text' AND pg_input_is_valid(block.value->>'text', 'jsonb')
            THEN (block.value->>'text')::jsonb
        WHEN jsonb_typeof(block.value) = 'string' AND pg_input_is_valid(block.value #>> '{}', 'jsonb')
            THEN (block.value #>> '{}')::jsonb
        ELSE block.value END AS value
) payload
JOIN sessions.sessions s ON s.session_uuid::text = payload.value #>> '{launch,session}'
JOIN requests.requests r ON r.session_id = s.id;
