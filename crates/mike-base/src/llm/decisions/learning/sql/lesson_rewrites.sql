SELECT r.from_lesson_id, r.to_lesson_id
  FROM memory.lesson_relations r
  JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
  JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
