-- Which lesson text a project review replaced with which, and when. From that time the newer text has
-- the older one's record.
SELECT r.from_lesson_id AS newer, r.to_lesson_id AS older, coalesce(r.decided_at, r.created_at) AS since
  FROM memory.lesson_relations r
  JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id AND k.code = 'supersedes'
  JOIN memory.lesson_relation_methods m ON m.id = r.method_id AND m.code = 'rewritten'
  JOIN memory.lesson_relation_statuses s ON s.id = r.status_id AND s.code = 'confirmed'
 WHERE r.decided_by = 'project_review'
   AND coalesce(r.decided_at, r.created_at) <= $1
