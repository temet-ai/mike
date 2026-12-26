SELECT p.place AS "place!", left(u.input ->> 'command', 2000) AS "command!"
  FROM unnest($1::text[], $2::timestamptz[], $3::timestamptz[])
       WITH ORDINALITY AS p(run_id, from_at, to_at, place)
  JOIN LATERAL (
        SELECT DISTINCT s.id
          FROM launch.launches l
          JOIN sessions.sessions s ON s.session_uuid = l.session_uuid
         WHERE l.run_id = p.run_id
       ) seat ON true
  JOIN tools.uses u
    ON u.session_id = seat.id
   AND u.created_at > p.from_at
   AND u.created_at <= p.to_at
   AND u.tool_name = 'Bash'
 WHERE u.input ->> 'command' IS NOT NULL
