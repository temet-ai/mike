SELECT count(*) AS "pushes!"
  FROM decisions.records r
  JOIN sessions.sessions s ON s.id = r.session_id
 WHERE s.session_uuid = $1
   AND r.point = 'fleet_stop_check'
   AND r.mode = 'on'
   AND r.applied = 'pushed_back'
   AND r.created_at > COALESCE($2::timestamptz, now() - interval '1 day')
