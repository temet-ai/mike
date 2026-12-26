SELECT near.id AS lesson_id,
       near.text AS "text!",
       near.project_id AS "project_id!",
       COALESCE(backed.projects, '{}') AS "backed_by!",
       near.shared AS "shared!",
       near.by_mike AS "by_mike!",
       near.distance AS "distance!"
  FROM (SELECT l.id, l.text, l.project_id, reach.shared, reach.by_mike,
               (l.embedding <=> $3::text::vector)::float4 AS distance
          FROM memory.lessons l
          JOIN memory.lesson_sources src ON src.id = l.source_id
         CROSS JOIN LATERAL (
               SELECT COALESCE(l.topic, '') LIKE 'shared:%' AS shared,
                      src.code = 'judge' AND COALESCE(l.topic, '') NOT LIKE 'verifier:%' AS by_mike) reach
         WHERE l.archived_at IS NULL
           AND src.code <> 'worked_example'
           AND l.agent_id IS NULL
           AND l.audience_role IS NULL
           AND l.embedding_model = $2
           AND (l.embedding <=> $3::text::vector) <= $4
           AND (l.project_id = $1 OR reach.shared OR reach.by_mike)
           AND NOT EXISTS (
               SELECT 1
                 FROM memory.lesson_relations r
                 JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'supersedes'
                 JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code = 'confirmed'
                WHERE r.to_lesson_id = l.id)
         ORDER BY l.embedding <=> $3::text::vector, l.id
         LIMIT $5) near
  LEFT JOIN LATERAL (
       SELECT array_agg(DISTINCT s.project_id) AS projects
         FROM memory.lesson_proposal_evidence e
         JOIN memory.operator_turns t ON t.id = e.operator_turn_id
         JOIN sessions.sessions s ON s.id = t.session_id
        WHERE e.lesson_id = near.id) backed ON true
 ORDER BY near.distance, near.id
