-- The first main-lane request of each session, whose system prompt names the session's own persona.
SELECT DISTINCT ON (r.session_id) r.session_id AS "session_id!",
       coalesce(r.request_envelope, r.request_body) AS "envelope!"
  FROM requests.requests r
  JOIN requests.turn_origins o ON o.id = r.turn_origin_id AND o.code IN ('primary', 'primary_first')
 WHERE r.session_id = ANY($1::bigint[])
   AND r.claude_code_agent_id IS NULL
   AND coalesce(r.request_envelope, r.request_body) IS NOT NULL
 ORDER BY r.session_id, r.id
