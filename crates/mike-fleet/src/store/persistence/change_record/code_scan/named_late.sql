SELECT f.id AS "id!", s.session_uuid AS "session!", f.path AS "path!", f.line AS "line!",
       f.rule_id AS "rule_id!", f.message AS "message!", f.fix
  FROM workspace.change_author_questions q
  JOIN workspace.change_events e ON e.id = q.change_event_id
  JOIN sessions.sessions s ON s.id = e.session_id
  JOIN workspace.code_findings f ON f.change_event_id = q.change_event_id
 WHERE q.machine_uuid = $1
   AND q.settled_at > $3::timestamptz - interval '1 day'
   AND s.ended_at IS NULL
   AND f.checkout = ANY($4::text[])
   AND f.delivered_request_id IS NULL
   AND f.delivered_at IS NULL
   AND f.outcome = 'open'
   AND f.severity = ANY($2::text[])
 ORDER BY f.id
 LIMIT 200
