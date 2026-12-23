SELECT l.id, COALESCE(p.merged_into_id, p.id) AS project_id, k.code AS kind, l.text, l.topic,
       l.revision, s.session_uuid::text AS source_session, l.audience, l.audience_role,
       l.machine_uuid::text AS machine, l.created_at,
       LEAST(l.expires_at, l.retired_at, replaced.at) AS gone_at,
       COALESCE(r.route, 'injection') AS route, pool.offered,
       CASE WHEN l.embedding_model = $2 THEN l.embedding::real[] END AS vector
  FROM memory.lessons l
  JOIN projects.projects p ON p.id = l.project_id
  JOIN memory.lesson_kinds k ON k.id = l.kind_id
  JOIN memory.lesson_stages g ON g.id = l.stage_id
  JOIN memory.lesson_sources o ON o.id = l.source_id
  LEFT JOIN memory.lesson_routes r ON r.lesson_id = l.id
  LEFT JOIN sessions.sessions s ON s.id = l.session_id
  LEFT JOIN (
       SELECT newer.to_lesson_id, min(COALESCE(newer.decided_at, newer.created_at)) AS at
         FROM memory.lesson_relations newer
         JOIN memory.lesson_relation_kinds kind ON kind.id = newer.kind_id
         JOIN memory.lesson_relation_statuses status ON status.id = newer.status_id
        WHERE kind.code = 'supersedes'
          AND status.code = 'confirmed'
        GROUP BY newer.to_lesson_id
       ) replaced ON replaced.to_lesson_id = l.id
 CROSS JOIN LATERAL (
       SELECT g.code IN ('daily', 'long_term')
              OR (g.code = 'raw'
                  AND o.code = 'operator'
                  AND NOT EXISTS (SELECT 1
                                    FROM memory.lesson_shape_findings f
                                   WHERE f.lesson_id = l.id
                                     AND f.resolution IS NULL)) AS offered
       ) pool
 WHERE l.agent_id IS NULL
   AND (pool.offered OR l.id = ANY($1::bigint[]))
 ORDER BY l.created_at DESC
