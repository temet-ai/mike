SELECT item.id::bigint AS item_id, count(*) AS tries
  FROM decisions.records r
 CROSS JOIN LATERAL jsonb_array_elements_text(r.composed -> 'verdict' -> 'unanswered') AS item(id)
 WHERE r.point = $1
   AND r.mode = 'on'
   AND r.created_at > now() - interval '7 days'
 GROUP BY 1
