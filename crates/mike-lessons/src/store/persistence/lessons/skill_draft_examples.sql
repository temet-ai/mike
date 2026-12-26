-- The worked examples that a draft of project $1's skill topic $2 may read as evidence, nearest first.
-- An example belongs to one topic at most: the one that holds the lesson nearest to it, within distance $3.
-- Two sessions must have found it independently, it must hold for every session of the project, and it must be neither
-- replaced nor disputed.
-- Both sets are materialized so that the nearest lesson is exact and not what an approximate index finds.
WITH skill_lessons AS MATERIALIZED (
    SELECT l.id, l.topic, l.embedding, l.embedding_model
      FROM memory.lessons l
      JOIN memory.lesson_stages ls ON ls.id = l.stage_id AND ls.code IN ('daily', 'long_term')
      LEFT JOIN memory.lesson_placements lp ON lp.id = l.placement_id
     WHERE l.project_id = $1
       AND l.archived_at IS NULL
       AND l.retired_at IS NULL
       AND l.embedding IS NOT NULL
       AND (l.placement_id IS NULL OR lp.code = 'skill')
       AND l.topic IS NOT NULL
       AND l.topic NOT LIKE 'shared:%'
       AND l.topic NOT LIKE 'verifier:%'
       AND l.topic NOT LIKE 'technique:%'
), examples AS MATERIALIZED (
    SELECT e.id, e.text, e.embedding, e.embedding_model
      FROM memory.lessons e
      JOIN memory.lesson_sources src ON src.id = e.source_id AND src.code = 'worked_example'
      JOIN memory.lesson_stages es ON es.id = e.stage_id AND es.code IN ('daily', 'long_term')
     WHERE e.project_id = $1
       AND e.topic LIKE 'technique:%'
       AND e.archived_at IS NULL
       AND e.retired_at IS NULL
       AND (e.expires_at IS NULL OR e.expires_at > now())
       AND e.embedding IS NOT NULL
       AND e.agent_id IS NULL
       AND e.machine_uuid IS NULL
       AND e.audience = 'any'
       AND e.audience_role IS NULL
       AND e.id IN (SELECT lesson_id FROM memory.worked_example_support WHERE sessions >= 2)
       AND NOT EXISTS (
           SELECT 1
             FROM memory.lesson_relations r
             JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'supersedes'
             JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code = 'confirmed'
            WHERE r.to_lesson_id = e.id)
)
SELECT e.id, e.text
  FROM examples e
 CROSS JOIN LATERAL (
       SELECT s.topic, s.embedding <=> e.embedding AS distance
         FROM skill_lessons s
        WHERE s.embedding_model = e.embedding_model
        ORDER BY distance, s.id
        LIMIT 1) nearest
 WHERE nearest.topic = $2
   AND nearest.distance <= $3
 ORDER BY nearest.distance, e.id
 LIMIT $4
