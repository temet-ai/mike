-- The lessons mike may give a session without being asked, on machine $1. A worked example (source
-- 'worked_example', topic 'technique:<slug>') is one of them only once two sessions of its project have
-- each proved the method by themselves and no lesson in use is said to contradict it. Until then only a
-- search or a recall by its topic finds it. A lesson with only one of the two marks is never given.
SELECT l.id, COALESCE(p.merged_into_id, p.id) AS project_id, lk.code AS kind, l.text, l.topic, l.agent_id,
       l.revision, lr.route, src_session.session_uuid::text AS source_session, l.audience, l.audience_role, p.project_path,
       lr.prompt_only_at IS NOT NULL OR EXISTS (
           SELECT 1
             FROM memory.lesson_relations r
             JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'supersedes'
             JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code = 'confirmed'
            WHERE r.from_lesson_id = l.id AND r.decided_by = 'project_review'
       ) AS only_for_prompts
  FROM memory.lessons l
  JOIN projects.projects p ON p.id = l.project_id
  LEFT JOIN memory.lesson_routes lr ON lr.lesson_id = l.id
  LEFT JOIN sessions.sessions src_session ON src_session.id = l.session_id
  JOIN memory.lesson_kinds lk ON lk.id = l.kind_id
  JOIN memory.lesson_stages ls ON ls.id = l.stage_id
  JOIN memory.lesson_sources src ON src.id = l.source_id
 WHERE (ls.code IN ('daily', 'long_term') OR (ls.code = 'raw' AND src.code = 'operator'))
   AND (l.expires_at IS NULL OR l.expires_at > NOW())
   AND l.retired_at IS NULL
   AND (l.machine_uuid IS NULL OR l.machine_uuid = $1)
   AND ((src.code <> 'worked_example' AND COALESCE(l.topic, '') NOT LIKE 'technique:%')
        OR l.id IN (SELECT lesson_id FROM memory.worked_example_support WHERE sessions >= 2))
   AND NOT EXISTS (
       SELECT 1
         FROM memory.lesson_relations r
         JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'supersedes'
         JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code = 'confirmed'
        WHERE r.to_lesson_id = l.id
   )
   AND (ls.code <> 'raw' OR NOT EXISTS (
       SELECT 1 FROM memory.lesson_shape_findings f
        WHERE f.lesson_id = l.id AND f.resolution IS NULL
   ))
 ORDER BY l.created_at DESC
