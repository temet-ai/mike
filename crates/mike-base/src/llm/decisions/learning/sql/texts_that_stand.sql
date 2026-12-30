SELECT g.id
  FROM jsonb_to_recordset($1::jsonb) AS g(id bigint, origins jsonb)
 WHERE NOT EXISTS (
       SELECT 1
         FROM jsonb_to_recordset(g.origins) AS o(kind text, id text, digest text)
        CROSS JOIN LATERAL (
              SELECT decisions.learning_origin_now(o.kind, o.id) AS digest
              OFFSET 0) now
        WHERE now.digest IS NULL
           OR NOT coalesce(o.digest IN ('here', now.digest), false))
