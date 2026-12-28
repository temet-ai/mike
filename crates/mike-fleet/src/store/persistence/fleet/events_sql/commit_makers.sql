SELECT DISTINCT ON (payload ->> 'sha')
       payload ->> 'sha' AS "sha!", session_uuid AS "session_uuid!", payload ->> 'seat' AS seat
  FROM launch.fleet_events
 WHERE kind = 'commit_landed'
   AND session_uuid IS NOT NULL
   AND payload ->> 'sha' = ANY($1::text[])
 ORDER BY payload ->> 'sha', id
