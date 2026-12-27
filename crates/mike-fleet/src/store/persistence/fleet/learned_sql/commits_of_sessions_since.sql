SELECT DISTINCT ON (e.session_id, e.detail ->> 'sha')
       e.session_id,
       e.checkout,
       e.detail ->> 'sha' AS sha
  FROM workspace.change_events e
 WHERE e.kind = 'commit'
   AND e.at >= $1
   AND e.session_id IS NOT NULL
   AND e.detail ->> 'sha' IS NOT NULL
 ORDER BY e.session_id, e.detail ->> 'sha', e.at
