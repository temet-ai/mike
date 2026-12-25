-- #1001: three compaction requests were recorded after their session's next context had begun, so the
-- lessons in their history were stored as supplies of that new context. The rows are named by id,
-- request and lesson, so another installation's rows with these ids stay. Their verdicts go with them
-- (ON DELETE CASCADE).
SET LOCAL lock_timeout = '2s';

DELETE FROM memory.supplied_items i
 USING (VALUES (22203, 1294451, 4739),
               (22241, 1300441, 5098),
               (22242, 1300441, 5072),
               (22243, 1300441, 4860),
               (22264, 1306366, 5012)) AS repeat (id, request_id, lesson_id)
 WHERE i.id = repeat.id
   AND i.request_id = repeat.request_id
   AND i.lesson_id = repeat.lesson_id;
