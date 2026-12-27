SELECT DISTINCT ON (e.detail ->> 'sha') e.detail ->> 'sha' AS sha, e.session_id
  FROM workspace.change_events e
 WHERE e.kind = 'commit'
   AND e.at >= $1
   AND e.session_id IS NOT NULL
   AND e.detail ->> 'sha' = ANY ($2)
 ORDER BY e.detail ->> 'sha', e.at
