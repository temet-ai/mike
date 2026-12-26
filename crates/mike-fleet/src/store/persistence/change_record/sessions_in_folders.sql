SELECT s.id AS "session_id!",
       s.cwd AS "cwd!"
  FROM sessions.sessions s
 WHERE s.last_seen >= $2::timestamptz - interval '2 hours'
   AND s.cwd IS NOT NULL
   AND EXISTS (
       SELECT 1
         FROM unnest($1::text[]) AS wanted(folder)
        WHERE s.cwd = wanted.folder
           OR starts_with(s.cwd, wanted.folder || '/')
           OR starts_with(wanted.folder, s.cwd || '/')
   )
 ORDER BY 1
