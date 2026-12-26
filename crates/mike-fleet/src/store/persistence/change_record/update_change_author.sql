UPDATE workspace.change_events
   SET session_id = $2,
       kind = $3,
       detail = (detail - 'naming') || $4::jsonb
 WHERE id = $1
   AND (detail ? 'naming' OR detail->>'author' = 'pending')
   AND (session_id, kind, detail)
       IS DISTINCT FROM ($2::bigint, $3::text, (detail - 'naming') || $4::jsonb)
