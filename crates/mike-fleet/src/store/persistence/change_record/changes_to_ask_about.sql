SELECT q.change_event_id,
       e.checkout,
       e.kind,
       e.paths[1] AS path,
       e.before_sha,
       e.after_sha,
       e.detail->>'branch' AS branch,
       e.detail->>'new' AS pushed,
       NULL::uuid AS seat,
       e.detail->'candidates' AS candidates,
       q.ref_home,
       e.detail->'folders' AS folders,
       NULL::jsonb AS worktrees,
       NULL::bigint AS owner,
       q.edits_from,
       q.shells_from,
       q.changed_at
  FROM workspace.change_author_questions q
  JOIN workspace.change_events e ON e.id = q.change_event_id
 WHERE q.machine_uuid = $1
   AND q.settled_at IS NULL
   AND q.ask_after <= $2
   AND q.changed_at > $2::timestamptz - interval '3 days'
 ORDER BY q.ask_after, q.change_event_id
 LIMIT 200
