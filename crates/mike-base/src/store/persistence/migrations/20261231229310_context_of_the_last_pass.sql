-- #1005: one answer can be made of several model passes, when the API runs a server-side tool such as
-- the advisor in the middle of it. Its usage then holds the sum of the passes, and each pass in
-- `iterations`. The sums stay as they are, because cost is worked out from them. The size of the
-- context is that of the last pass, and what an answer found in the prompt cache is what its first
-- pass read. An `advisor_message` pass is another model's call and is neither.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION responses.first_pass(token_usage jsonb) RETURNS jsonb
LANGUAGE sql IMMUTABLE PARALLEL SAFE
RETURN COALESCE(jsonb_path_query_array(token_usage, '$.iterations[*] ? (@.type == "message")') -> 0, token_usage);

CREATE FUNCTION responses.last_pass(token_usage jsonb) RETURNS jsonb
LANGUAGE sql IMMUTABLE PARALLEL SAFE
RETURN COALESCE(jsonb_path_query_array(token_usage, '$.iterations[*] ? (@.type == "message")') -> -1, token_usage);

CREATE FUNCTION responses.token_count(usage jsonb, field text) RETURNS bigint
LANGUAGE sql IMMUTABLE PARALLEL SAFE
RETURN CASE WHEN (usage ->> field) ~ '^[0-9]+$' THEN (usage ->> field)::bigint END;

CREATE FUNCTION responses.context_tokens(token_usage jsonb) RETURNS bigint
LANGUAGE sql IMMUTABLE PARALLEL SAFE
RETURN responses.token_count(responses.last_pass(token_usage), 'input_tokens')
     + COALESCE(responses.token_count(responses.last_pass(token_usage), 'cache_read_input_tokens'), 0)
     + COALESCE(responses.token_count(responses.last_pass(token_usage), 'cache_creation_input_tokens'), 0);

CREATE OR REPLACE VIEW runtime.model_call_facts AS
SELECT r.id, r.id AS request_id, r.request_number, r.session_id, r.project_id,
       r.model, r.created_at, r.completed_at,
       (EXTRACT(EPOCH FROM (r.completed_at - r.created_at)) * 1000)::double precision AS duration_ms,
       CASE st.code WHEN 'pending' THEN 'Pending' WHEN 'streaming' THEN 'Streaming'
         WHEN 'complete' THEN 'Complete' WHEN 'error' THEN 'Error: ' || COALESCE(er.message, '') END AS live_status,
       rs.response_status, rs.input_tokens::bigint AS input_tokens,
       rs.output_tokens::bigint AS output_tokens,
       rs.cache_read_input_tokens::bigint AS cache_read_input_tokens,
       rs.cache_creation_input_tokens::bigint AS cache_creation_input_tokens,
       r.subagent_persona IS NULL AND origin.code IN ('primary', 'primary_first') AS primary_lane,
       'own'::text AS usage_scope, 'call'::text AS usage_basis,
       responses.context_tokens(rs.token_usage) AS context_tokens
  FROM requests.requests r
  JOIN requests.statuses st ON st.id = r.status_id
  LEFT JOIN requests.turn_origins origin ON origin.id = r.turn_origin_id
  LEFT JOIN LATERAL (SELECT e.message FROM requests.errors e WHERE e.request_id = r.id
                     ORDER BY e.id DESC LIMIT 1) er ON st.code = 'error'
  LEFT JOIN responses.responses rs ON rs.request_id = r.id
 WHERE NOT EXISTS (SELECT 1 FROM runtime.session_facts f WHERE f.session_id = r.session_id)
UNION ALL
SELECT c.id, NULL::bigint, NULL::bigint, c.session_id, s.project_id,
       COALESCE(c.observed_model, c.requested_model), c.observed_at,
       CASE WHEN c.status IN ('complete', 'completed', 'failed', 'error', 'aborted') THEN c.observed_at END,
       c.duration_ms::double precision,
       CASE c.status WHEN 'active' THEN 'Streaming' WHEN 'pending' THEN 'Pending'
         WHEN 'complete' THEN 'Complete' WHEN 'completed' THEN 'Complete'
         WHEN 'failed' THEN 'Error' WHEN 'error' THEN 'Error' WHEN 'aborted' THEN 'Interrupted' END,
       c.http_status, c.input_tokens, c.output_tokens, c.cached_input_tokens, NULL::bigint,
       true, c.usage_scope, c.usage_basis, c.input_tokens
  FROM runtime.model_calls c
  JOIN sessions.sessions s ON s.id = c.session_id
  LEFT JOIN (SELECT DISTINCT session_id FROM runtime.model_calls
             WHERE source = 'responses_wire' AND (input_tokens IS NOT NULL OR output_tokens IS NOT NULL)) wire
    ON wire.session_id = c.session_id
  LEFT JOIN (SELECT DISTINCT session_id FROM runtime.model_calls
             WHERE source = 'otel' AND (input_tokens IS NOT NULL OR output_tokens IS NOT NULL)) otel
    ON otel.session_id = c.session_id
 WHERE (c.source <> 'otel' OR wire.session_id IS NULL)
   AND (c.source <> 'responses_wire' OR wire.session_id IS NOT NULL OR otel.session_id IS NULL);
