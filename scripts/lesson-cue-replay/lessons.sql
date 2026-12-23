SELECT l.id, COALESCE(p.merged_into_id, p.id) AS project_id, k.code AS kind, l.text, l.topic,
       l.revision, s.session_uuid::text AS source_session, l.created_at,
       CASE WHEN l.embedding_model = $2 THEN l.embedding::real[] END AS vector
  FROM memory.lessons l
  JOIN projects.projects p ON p.id = l.project_id
  JOIN memory.lesson_kinds k ON k.id = l.kind_id
  JOIN memory.lesson_stages g ON g.id = l.stage_id
  LEFT JOIN memory.lesson_routes r ON r.lesson_id = l.id
  LEFT JOIN sessions.sessions s ON s.id = l.session_id
 WHERE l.agent_id IS NULL
   AND (l.id = ANY($1::bigint[])
        OR (g.code IN ('daily', 'long_term')
            AND l.retired_at IS NULL
            AND COALESCE(r.route, 'injection') = 'injection'))
 ORDER BY l.created_at DESC
