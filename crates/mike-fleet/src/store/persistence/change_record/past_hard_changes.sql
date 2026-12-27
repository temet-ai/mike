SELECT e.id,
       e.checkout,
       e.paths[1] AS path,
       e.before_sha,
       e.after_sha,
       e.at
  FROM workspace.change_events e
 WHERE e.id < $1
   AND e.id > greatest($2::bigint, coalesce(
           (SELECT x.id FROM workspace.change_events x WHERE x.at < $3::timestamptz ORDER BY x.id DESC LIMIT 1), 0))
   AND e.at <= $4::timestamptz
   AND cardinality(e.paths) = 1
   AND e.after_sha IS NOT NULL
   AND NOT e.detail ? 'brought_by'
   AND NOT EXISTS (SELECT 1 FROM decisions.items i
                    WHERE i.item_key = 'change:' || e.id AND i.axis = 'who')
   AND ((e.kind = 'shell_change'
         AND (e.detail ->> 'proven_by' = 'whole_text'
              OR (NOT $7
                  AND (e.detail ->> 'author' = 'jev'
                       OR (e.detail ->> 'author' = 'unknown'
                           AND jsonb_array_length(coalesce(e.detail -> 'candidates', '[]')) > 1)
                       OR e.detail ? 'proven_by'))))
        OR (e.kind = 'edit' AND e.detail ->> 'content_verified' = 'true' AND e.id % $6 = 0))
 ORDER BY e.id DESC
 LIMIT $5
