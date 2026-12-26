SELECT l.id AS lesson_id, l.text, src.code = 'worked_example' AS is_example,
       (l.retired_at IS NOT NULL OR l.archived_at IS NOT NULL) AS withdrawn,
       (l.embedding <=> $3::text::vector)::float8 AS distance
  FROM memory.lessons l
  JOIN memory.lesson_sources src ON src.id = l.source_id
  LEFT JOIN memory.lesson_archived_reasons gone ON gone.id = l.archived_reason_id
 WHERE l.project_id = $1
   AND l.embedding_model = $2
   AND (l.archived_at IS NULL OR gone.code = 'rejected_by_operator')
   AND (l.expires_at IS NULL OR l.expires_at > now())
   AND (l.embedding <=> $3::text::vector) <= $4
   AND NOT EXISTS (
       SELECT 1
         FROM memory.lesson_relations r
         JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'supersedes'
         JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code = 'confirmed'
        WHERE r.to_lesson_id = l.id)
 ORDER BY l.embedding <=> $3::text::vector, l.id
 LIMIT $5
