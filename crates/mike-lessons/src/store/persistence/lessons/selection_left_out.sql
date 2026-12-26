-- Lessons with a settled supply that selection_supplies.sql leaves out because of its session, because of where
-- the lesson came from, or because the lesson was reworded since, and from when a lesson's live record may have counted it. The record and the
-- situation that a later decision kept for such a lesson are worked out again without it. $1 pins the read.
WITH settled AS MATERIALIZED (
    SELECT g.supplied_item_id AS item_id, min(g.available_at) AS since, max(g.available_at) AS at
      FROM decisions.lesson_receipt_log g
     WHERE g.recorded_at <= $1
       AND ((g.both_ways AND g.applicable IS NOT NULL) OR g.verdict IN ('used', 'ignored'))
       AND g.writer IN ('operator', 'git', 'session', 'code')
     GROUP BY g.supplied_item_id
)
SELECT i.lesson_id, min(settled.since) AS since
  FROM settled
  JOIN memory.supplied_items i ON i.id = settled.item_id
  JOIN memory.lessons rule ON rule.id = i.lesson_id
 WHERE i.item_kind = 'lesson'
   AND (eval.has_seen_excluded(i.session_id, i.request_id, settled.at)
        OR decisions.learning_origin_now('lesson', rule.id::text) IS NULL
        OR eval.lesson_has_seen_excluded(rule.id)
        OR regexp_replace(btrim(i.item_text), '\s+', ' ', 'g')
           <> regexp_replace(btrim(rule.text), '\s+', ' ', 'g')
        OR EXISTS (SELECT 1 FROM decisions.learning_reserved_groups kept_back
                    WHERE kept_back.group_key = decisions.learning_group(i.session_id)))
 GROUP BY i.lesson_id
