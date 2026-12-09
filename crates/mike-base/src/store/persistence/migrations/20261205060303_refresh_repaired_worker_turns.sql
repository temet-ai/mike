-- Recounts the closed turns whose stored counts no longer match their requests
-- (temet-ai/mike#637): 20261205060302 moved worker requests out of the turns open at their
-- time and into the turns that started their agents. A turn is recounted (tool calls, errors,
-- tools, files, skills, agents, tokens and text) when its stored tool call count or token
-- totals differ from its requests' tool uses and responses. Only sessions with an Agent
-- dispatch that names its worker or a Workflow call can hold a moved request; each turn is
-- counted through idx_requests_operator_turn_id. On the capture database on 2026-12-04, with
-- 170102's moves applied, 1,265 turns: 1,250 the moves touched and 15 already stale. Open
-- turns are counted when they close. Running it again recounts nothing.
SET LOCAL lock_timeout = '5s';
SET LOCAL jit = off;

WITH worker_sessions AS MATERIALIZED (
    SELECT u.session_id
      FROM agents.dispatches d
      JOIN tools.uses u ON u.id = d.tool_use_id
     WHERE d.worker_producer_id IS NOT NULL
    UNION
    SELECT u.session_id
      FROM tools.uses u
     WHERE u.tool_name = 'Workflow'
), candidates AS MATERIALIZED (
    SELECT t.id, t.tool_call_count, t.total_input_tokens, t.total_output_tokens
      FROM worker_sessions s
      JOIN memory.operator_turns t ON t.session_id = s.session_id
     WHERE t.closed_at IS NOT NULL
), stale AS (
    SELECT c.id
      FROM candidates c
     CROSS JOIN LATERAL (
         SELECT count(u.id) AS calls
           FROM requests.requests r
           JOIN tools.uses u ON u.request_id = r.id
          WHERE r.operator_turn_id = c.id
     ) calls
     CROSS JOIN LATERAL (
         SELECT coalesce(sum(resp.input_tokens), 0) AS input_tokens,
                coalesce(sum(resp.output_tokens), 0) AS output_tokens
           FROM requests.requests r
           JOIN responses.responses resp ON resp.request_id = r.id
          WHERE r.operator_turn_id = c.id
     ) tokens
     WHERE c.tool_call_count IS DISTINCT FROM calls.calls
        OR c.total_input_tokens IS DISTINCT FROM tokens.input_tokens
        OR c.total_output_tokens IS DISTINCT FROM tokens.output_tokens
)
SELECT memory.refresh_inherited_turns(array_agg(id))
  FROM stale
HAVING count(*) > 0;
