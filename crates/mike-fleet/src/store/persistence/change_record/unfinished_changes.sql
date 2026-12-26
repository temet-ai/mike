WITH newest AS (
    SELECT e.id, e.checkout, e.kind, e.paths, e.before_sha, e.after_sha, e.detail, e.at,
           coalesce((e.detail->'naming'->>'looked_back_ms')::bigint, 2300) * interval '1 millisecond' AS looked_back
      FROM workspace.change_events e
     WHERE e.checkout = $1
     ORDER BY e.id DESC
     LIMIT 20000
)
SELECT n.id AS "change_event_id!",
       n.checkout AS "checkout!",
       n.kind AS "kind!",
       n.paths[1] AS path,
       n.before_sha,
       n.after_sha,
       n.detail->>'branch' AS branch,
       n.detail->>'new' AS pushed,
       (n.detail->'naming'->>'seat')::uuid AS seat,
       NULL::jsonb AS candidates,
       NULL::text AS ref_home,
       n.detail->'naming'->'folders' AS folders,
       n.detail->'naming'->'worktrees' AS worktrees,
       (n.detail->'naming'->>'owner')::bigint AS owner,
       n.at - n.looked_back
         - CASE WHEN n.kind IN ('edit', 'shell_change')
                THEN $2::bigint * interval '1 millisecond'
                ELSE interval '0' END AS "edits_from!",
       n.at - n.looked_back AS "shells_from!",
       n.at AS "changed_at!"
  FROM newest n
 WHERE n.at > $3::timestamptz - interval '1 day'
   AND n.kind IN ('edit', 'shell_change', 'commit', 'push')
   AND (n.detail ? 'naming' OR n.detail->>'author' = 'pending')
   AND coalesce((n.detail->'naming'->>'machine')::uuid, $4) IS NOT DISTINCT FROM $4
 ORDER BY n.id
