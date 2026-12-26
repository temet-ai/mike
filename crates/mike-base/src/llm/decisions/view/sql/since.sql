SELECT min(r.created_at)
  FROM decisions.records r
 WHERE r.point = $1 AND r.question_set = $2 AND r.mode IN ('on', 'shadow')
   AND coalesce(r.served_model, r.model_requested) = $3
   AND r.created_at >= now() - interval '90 days'
