SELECT l.run_id AS "run_id!", s.id AS "session_id!", min(l.created_at) AS "started_at!"
  FROM launch.launches l
  JOIN sessions.sessions s ON s.session_uuid = l.session_uuid
 WHERE l.run_id = ANY ($1)
 GROUP BY l.run_id, s.id
