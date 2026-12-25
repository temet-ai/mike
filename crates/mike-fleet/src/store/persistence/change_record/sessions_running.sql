SELECT s.id
  FROM sessions.sessions s
 WHERE s.id = ANY($1)
   AND s.ended_at IS NULL
