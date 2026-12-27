SELECT DISTINCT ON (d.variant, d.axis, d.item_key) d.variant, d.axis, d.item_key,
       decisions.acted_on(d.question, d.effective) AS acted
  FROM decisions.decided_items d
 WHERE d.point = $1
   AND d.item_key = ANY($2)
   AND d.eligibility = 'eligible'
   AND decisions.acted_on(d.question, d.effective) IS NOT NULL
 ORDER BY d.variant, d.axis, d.item_key, d.decided_at DESC, d.item_id DESC
