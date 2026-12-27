SELECT jsonb_build_object('note', n.note_uuid, 'author', s.session_uuid, 'drawn_at', n.created_at, 'data', n.data)
  FROM workspace.session_notes n
  JOIN sessions.sessions s ON s.id = n.session_id
 WHERE n.tags @> ARRAY['decision-sample'] AND n.kind = 'decision_sample' AND n.status = 'done'
   AND jsonb_typeof(n.data -> 'draws') = 'array'
   AND ($(sample) IS NULL OR n.data ->> 'sample' = $(sample))
   AND n.created_at >= now() - make_interval(days => $(days))
 ORDER BY n.id;
