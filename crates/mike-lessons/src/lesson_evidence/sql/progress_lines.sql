SELECT e.id, e.summary AS text, s.id AS session_id, e.created_at AS at,
       decisions.learning_group(s.id) AS group_key,
       jsonb_build_array(decisions.learning_origin('thread_log', e.id::text)) AS origins
  FROM work.thread_log e
  JOIN sessions.sessions s ON s.session_uuid = e.session_uuid AND s.launcher IS DISTINCT FROM 'mike_job'
 WHERE e.kind = 'checkpoint' AND e.created_at >= $1
   AND NOT coalesce(e.data ? 'imported_from', false)
 ORDER BY e.id
