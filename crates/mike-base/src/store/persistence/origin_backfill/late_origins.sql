-- Turns filed as typed by the operator, with what says who really wrote their prompt: the header the
-- request came with, the client that sent it and the session's folder. A launch is no evidence: it can be
-- later than the prompt, when a person's session is resumed by a program. $3 names turns
-- to read whatever their date, also those already filed as the launcher's whose conclusions still
-- stand. A turn that a person gave back to the operator is never read.
SELECT t.id AS "turn_id!", t.session_id AS "session_id!", t.created_at AS "created_at!",
       s.session_uuid AS "session_uuid!", s.cwd AS "cwd?",
       sent.origin AS "origin_header?", sent.user_agent AS "user_agent?"
  FROM memory.operator_turns t
  JOIN sessions.sessions s ON s.id = t.session_id
  JOIN requests.requests r ON r.id = t.start_request_id
  LEFT JOIN LATERAL (
       SELECT max(h.pair ->> 1) FILTER (WHERE lower(h.pair ->> 0) = 'x-session-origin') AS origin,
              max(h.pair ->> 1) FILTER (WHERE lower(h.pair ->> 0) = 'user-agent') AS user_agent
         FROM jsonb_array_elements(r.request_headers) AS h(pair)
  ) sent ON TRUE
 WHERE ((t.opened_by = 'operator' AND t.created_at >= $1 AND t.created_at < $2)
        OR (t.opened_by IN ('operator', 'launcher') AND t.id = ANY($3::bigint[])))
   AND NOT EXISTS (SELECT 1 FROM prompt_kinds.classifications c
                    WHERE c.request_id = t.start_request_id AND c.rule = 'person')
 ORDER BY t.id
