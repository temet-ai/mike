SELECT e.id,
       e.checkout,
       e.paths[1] AS path,
       e.before_sha,
       e.after_sha,
       e.at
  FROM workspace.change_events e
 WHERE e.id < $1
   AND e.at >= $2::timestamptz - interval '60 days'
   AND e.kind = 'shell_change'
   AND cardinality(e.paths) = 1
   AND e.after_sha IS NOT NULL
   AND e.detail ->> 'author' IN ('unknown', 'jev')
   AND NOT e.detail ? 'brought_by'
   AND (e.detail ->> 'author' = 'jev' OR jsonb_array_length(coalesce(e.detail -> 'candidates', '[]')) > 1)
 ORDER BY e.id DESC
 LIMIT $3
