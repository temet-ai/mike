-- Turns filed as typed by the operator, with what says who really wrote their prompt: the header the
-- request came with, the session's folder and, for a session's first turn, its launch. $3 names turns
-- to read whatever their date.
SELECT t.id AS "turn_id!", t.session_id AS "session_id!", t.created_at AS "created_at!",
       s.session_uuid AS "session_uuid!", s.cwd AS "cwd?", s.launcher AS "launcher?",
       COALESCE(la.prompt_present, FALSE) AS "has_brief!",
       sent.origin AS "origin_header?", sent.user_agent AS "user_agent?",
       NOT EXISTS (SELECT 1 FROM memory.operator_turns e
                    WHERE e.session_id = t.session_id
                      AND e.start_request_id < t.start_request_id) AS "opens_session!"
  FROM memory.operator_turns t
  JOIN sessions.sessions s ON s.id = t.session_id
  JOIN requests.requests r ON r.id = t.start_request_id
  LEFT JOIN LATERAL (
       SELECT max(h.pair ->> 1) FILTER (WHERE lower(h.pair ->> 0) = 'x-session-origin') AS origin,
              max(h.pair ->> 1) FILTER (WHERE lower(h.pair ->> 0) = 'user-agent') AS user_agent
         FROM jsonb_array_elements(r.request_headers) AS h(pair)
  ) sent ON TRUE
  LEFT JOIN LATERAL (
       SELECT l.prompt_present
         FROM launch.launches l
        WHERE l.session_uuid = s.session_uuid
        ORDER BY l.created_at, l.id
        LIMIT 1
  ) la ON TRUE
 WHERE t.opened_by = 'operator'
   AND ((t.created_at >= $1 AND t.created_at < $2) OR t.id = ANY($3::bigint[]))
 ORDER BY t.id
