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
            AND (l.expires_at IS NULL OR l.expires_at > now())
            AND NOT EXISTS (
                SELECT 1
                  FROM memory.lesson_relations newer
                  JOIN memory.lesson_relation_kinds kind ON kind.id = newer.kind_id
                  JOIN memory.lesson_relation_statuses status ON status.id = newer.status_id
                 WHERE newer.to_lesson_id = l.id
                   AND kind.code = 'supersedes'
                   AND status.code = 'confirmed')
            AND COALESCE(r.route, 'injection') = 'injection'))
 ORDER BY l.created_at DESC
