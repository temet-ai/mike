SELECT DISTINCT ON (i.item_key)
       i.item_key, i.decided_at, i.answer AS incumbent,
       i.features -> i.question_key AS features
  FROM decisions.decided_items i
 WHERE i.point = 'topic_merge' AND i.axis = 'candidate_*' AND i.variant = $2
   AND i.item_key = ANY($1)
   AND i.eligibility = 'eligible' AND i.left_out_by IS NULL
   AND jsonb_typeof(i.features -> i.question_key) = 'object'
 ORDER BY i.item_key, i.decided_at DESC
