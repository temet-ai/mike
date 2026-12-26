SELECT p.point, n.asked_at, n.question_set, n.model, n.model_requested, a.applied_at
  FROM unnest($1::text[]) AS p(point)
  JOIN LATERAL (
       SELECT r.created_at AS asked_at, r.question_set,
              coalesce(r.served_model, r.model_requested) AS model, r.model_requested
         FROM decisions.records r
        WHERE r.point = p.point AND r.mode IN ('on', 'shadow')
        ORDER BY r.created_at DESC LIMIT 1) n ON true
  LEFT JOIN LATERAL (
       SELECT r.created_at AS applied_at
         FROM decisions.records r
        WHERE r.point = p.point AND r.mode = 'on' AND r.applied <> 'none'
        ORDER BY r.created_at DESC LIMIT 1) a ON true
