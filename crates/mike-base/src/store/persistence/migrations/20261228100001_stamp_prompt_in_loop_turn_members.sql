-- Stamps the requests of the turns 20261228100000 opened (temet-ai/mike#574): every request of
-- the session with no turn whose id lies in the turn's span joins it. A turn that starts at a
-- tool-loop request and was created in the last 15 days is one of those turns or one the live
-- path opened, whose requests already carry it. Running it again stamps nothing.
SET LOCAL lock_timeout = '5s';
SET LOCAL jit = off;

WITH turns AS MATERIALIZED (
    SELECT t.id, t.session_id, t.start_request_id, t.end_request_id
      FROM memory.operator_turns t
      JOIN requests.requests s ON s.id = t.start_request_id
      JOIN requests.turn_types tt ON tt.id = s.turn_type_id AND tt.code = 'tool_loop'
     WHERE t.created_at > now() - interval '15 days'
)
UPDATE requests.requests r
   SET operator_turn_id = t.id
  FROM turns t
 WHERE r.session_id = t.session_id
   AND r.id BETWEEN t.start_request_id AND t.end_request_id
   AND r.operator_turn_id IS NULL;
