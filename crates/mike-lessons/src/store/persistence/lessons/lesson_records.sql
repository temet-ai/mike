-- The record that lesson selection reads. A lesson in memory.prompt_only_lessons has the supplies of
-- every text of its line, except those in the rules file ('standing'); any other lesson has its own.
WITH record_texts AS MATERIALIZED (
    SELECT asked.lesson_id, COALESCE(p.text_id, asked.lesson_id) AS text_id,
           p.lesson_id IS NOT NULL AS prompt_only
      FROM unnest($1::bigint[]) AS asked(lesson_id)
      LEFT JOIN memory.prompt_only_lessons p ON p.lesson_id = asked.lesson_id
),
judged AS (
    SELECT r.lesson_id, i.session_id,
           bool_or(COALESCE(v.hand_verdict, v.verdict) = 'used') AS used,
           bool_or(COALESCE(v.hand_verdict, v.verdict) IN ('corrected_anyway', 'came_back')) AS corrected,
           bool_or(COALESCE(v.hand_verdict, v.verdict) <> 'not_applicable') AS applicable
      FROM record_texts r
      JOIN memory.supplied_items i ON i.lesson_id = r.text_id AND i.item_kind = 'lesson'
      JOIN memory.supplied_item_verdicts v ON v.supplied_item_id = i.id
     WHERE NOT (r.prompt_only AND i.route = 'standing')
       AND decisions.verdict_writer(v.model, v.hand_verdict IS NOT NULL) <> 'our_model'
     GROUP BY r.lesson_id, i.session_id
)
SELECT j.lesson_id AS "lesson_id!",
       count(*) FILTER (WHERE j.applicable) AS "judged!",
       count(*) FILTER (WHERE j.used) AS "used!",
       count(*) FILTER (WHERE NOT j.used AND j.corrected) AS "corrected_anyway!",
       count(*) FILTER (WHERE j.applicable AND NOT j.used AND NOT j.corrected) AS "ignored!",
       count(*) FILTER (WHERE NOT j.applicable) AS "not_applicable!",
       count(*) AS "judged_all!"
  FROM judged j
 GROUP BY j.lesson_id
