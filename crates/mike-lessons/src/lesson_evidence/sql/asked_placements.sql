SELECT DISTINCT ON (i.item_key, i.axis)
       i.variant, i.axis, i.item_key, i.project_id, i.group_key, i.session_id, i.decided_at, i.answer AS incumbent,
       i.features -> i.question_key AS features, coalesce(i.state ->> 'new_lesson', i.state ->> 'lesson') AS text
  FROM decisions.decided_items i
 WHERE i.point = 'lesson_relate' AND i.axis IN ('home', 'covered_by')
   AND i.eligibility = 'eligible' AND i.left_out_by IS NULL
   AND i.project_id IS NOT NULL AND i.decided_at >= $1
   AND coalesce(i.state ->> 'new_lesson', i.state ->> 'lesson') IS NOT NULL
   AND jsonb_typeof(i.features -> i.question_key) = 'object'
 ORDER BY i.item_key, i.axis, i.decided_at DESC
