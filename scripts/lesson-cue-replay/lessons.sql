SELECT l.id, COALESCE(p.merged_into_id, p.id) AS project_id, k.code AS kind, l.text, l.topic,
       l.revision, s.session_uuid::text AS source_session, l.audience, l.audience_role,
       l.machine_uuid::text AS machine, l.created_at,
       LEAST(l.expires_at, l.retired_at, l.archived_at, replaced.at) AS gone_at,
       COALESCE(r.route, 'injection') AS route, pool.offered IS TRUE AS offered,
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
  LEFT JOIN (
       SELECT DISTINCT ON (a.lesson_id) a.lesson_id, earlier.code
         FROM memory.consolidation_actions a
         JOIN memory.lesson_stages earlier ON earlier.id = a.before_stage_id
         JOIN memory.lesson_stages later ON later.id = a.after_stage_id
        WHERE later.code = 'archived'
        ORDER BY a.lesson_id, a.id DESC
       ) before_archive ON before_archive.lesson_id = l.id
 CROSS JOIN LATERAL (
       SELECT CASE WHEN g.code = 'archived' THEN before_archive.code ELSE g.code END AS code
       ) stage
 CROSS JOIN LATERAL (
       SELECT stage.code IN ('daily', 'long_term')
              OR (stage.code = 'raw'
                  AND o.code = 'operator'
                  AND NOT EXISTS (SELECT 1
                                    FROM memory.lesson_shape_findings f
                                   WHERE f.lesson_id = l.id
                                     AND f.resolution IS NULL)) AS offered
       ) pool
 WHERE l.agent_id IS NULL
   AND (pool.offered IS TRUE OR l.id = ANY($1::bigint[]))
 ORDER BY l.created_at DESC
