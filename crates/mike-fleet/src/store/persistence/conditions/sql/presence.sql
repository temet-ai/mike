SELECT s.session_uuid AS "session_uuid!",
       s.project_id AS "project_id!",
       s.last_seen AS "last_request_at!",
       COALESCE(s.cwd, r.cwd) AS cwd,
       COALESCE(r.session_id IS NOT NULL
                AND l.lifecycle IN ('active', 'open'), false) AS "live!"
  FROM sessions.sessions s
  LEFT JOIN workspace.session_registrations r ON r.session_id = s.id
  JOIN sessions.session_lifecycle l ON l.session_id = s.id
 WHERE s.session_uuid = $1
