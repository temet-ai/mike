SELECT jsonb_build_object('note', n.note_uuid, 'author', s.session_uuid, 'status', n.status,
                          'recorded_at', n.created_at, 'updated_at', n.updated_at, 'data', n.data)
  FROM workspace.session_notes n
  JOIN sessions.sessions s ON s.id = n.session_id
 WHERE n.tags @> ARRAY['decision-evidence'] AND n.kind = 'decision_observations'
   AND ($(withdrawn) OR n.status = 'done')
   AND ($(author) IS NULL OR s.session_uuid = $(author)::uuid)
   AND ($(question) IS NULL OR strpos(lower(n.data ->> 'question'), lower($(question))) > 0)
   AND n.updated_at >= now() - make_interval(days => $(days))
 ORDER BY n.id;
