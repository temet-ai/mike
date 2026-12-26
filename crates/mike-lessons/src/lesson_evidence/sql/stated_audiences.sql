SELECT DISTINCT ON (e.item_key)
       l.id, l.project_id, k.code AS kind,
       CASE WHEN reworded.id IS NULL THEN l.text ELSE reworded.old_value END AS text,
       CASE WHEN moved.id IS NULL THEN l.topic ELSE moved.old_value END AS topic,
       l.created_at, l.session_id, e.value AS audience, e.writer, e.source, e.source_version,
       e.source_key, e.item_key, e.available_at, decisions.learning_group(l.session_id) AS group_key,
       jsonb_build_array(decisions.learning_origin('lesson', l.id::text)) AS origins
  FROM decisions.evidence e
  JOIN memory.lessons l ON l.id = (e.detail ->> 'lesson_id')::bigint
  JOIN memory.lesson_kinds k ON k.id = l.kind_id
  JOIN sessions.sessions s ON s.id = l.session_id AND s.launcher IS DISTINCT FROM 'mike_job'
  LEFT JOIN LATERAL (
        SELECT x.id, x.old_value FROM memory.lesson_changes x
         WHERE x.lesson_id = l.id AND x.field = 'text' ORDER BY x.id LIMIT 1) reworded ON true
  LEFT JOIN LATERAL (
        SELECT x.id, x.old_value FROM memory.lesson_changes x
         WHERE x.lesson_id = l.id AND x.field = 'topic' ORDER BY x.id LIMIT 1) moved ON true
 WHERE e.point = 'lesson_audience' AND e.source = 'authored_audience'
   AND e.state = 'settled' AND NOT e.withdrawn
   AND l.created_at >= $1
 ORDER BY e.item_key, e.observation DESC
