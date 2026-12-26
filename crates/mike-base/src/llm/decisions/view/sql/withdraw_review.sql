SELECT decisions.observe(coalesce(jsonb_agg(to_jsonb(e) || jsonb_build_object('withdrawn', true)), '[]'::jsonb))
  FROM (SELECT DISTINCT ON (axis, item_key) *
          FROM decisions.evidence
         WHERE point = $1 AND source = $2 AND source_key = $3
         ORDER BY axis, item_key, observation DESC) e
 WHERE NOT e.withdrawn
