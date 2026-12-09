-- Recounts the closed turns whose stored counts no longer match their requests
-- (temet-ai/mike#637): 20261205100100 moved agents' side calls (agent_label_sidecar,
-- web_fetch_sidecar) out of the turns open at their time and into the turns that started
-- their agents. The same recount as 20261205060303: a turn is recounted when its stored tool
-- call count or token totals differ from its requests' tool uses and responses, only in
-- sessions with an Agent dispatch that names its worker or a Workflow call. Open turns are
-- counted when they close. Running it again recounts nothing.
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
