-- A correction is kept once, with one lesson, but it can be behind several. A lesson that was too
-- long is rewritten into several rules, and only the first of them holds the correction. The others
-- could never be promoted, which asks for a correction behind them, and stayed on the page of lessons
-- that wait for a person. 90 had gathered there by 23 December 2026.
SET LOCAL lock_timeout = '2s';

CREATE VIEW memory.lesson_backers_v AS
SELECT l.id AS lesson_id, l.id AS holder_id
  FROM memory.lessons l
UNION
SELECT r.from_lesson_id, r.to_lesson_id
  FROM memory.lesson_relations r
  JOIN memory.lesson_relation_kinds k ON k.id = r.kind_id
  JOIN memory.lesson_relation_methods m ON m.id = r.method_id
 WHERE k.code IN ('supersedes', 'refines')
   AND m.code = 'write_time'
UNION
SELECT piece.from_lesson_id, other.from_lesson_id
  FROM memory.lesson_relations piece
  JOIN memory.lesson_relation_methods m ON m.id = piece.method_id
  JOIN memory.lesson_relations other
    ON other.to_lesson_id = piece.to_lesson_id AND other.method_id = piece.method_id
 WHERE m.code = 'rewritten';

COMMENT ON VIEW memory.lesson_backers_v IS
'The lessons whose corrections count for a lesson when it is promoted: the lesson itself, one it replaced or refined when it was written, and the other rules that were rewritten from the same text.';
