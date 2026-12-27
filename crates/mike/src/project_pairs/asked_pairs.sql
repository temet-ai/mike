SELECT DISTINCT ON (d.item_key)
       d.item_key,
       d.group_key,
       d.decided_at,
       d.features -> d.question_key AS features,
       d.effective #>> '{}' AS did
  FROM decisions.decided_items d
 WHERE d.item_key = ANY ($1)
   AND d.point = $2
   AND d.variant = $3
   AND d.axis = $4
   AND d.eligibility = 'eligible'
   AND d.left_out_by IS NULL
 ORDER BY d.item_key, d.decided_at, d.item_id
