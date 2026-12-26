SELECT c.id,
       c.run_id,
       c.command,
       COALESCE(c.executing_at, c.started_at) AS "began_at!",
       c.finished_at,
       c.exit_code,
       (c.state_after IS NOT DISTINCT FROM c.state) AS "verified!",
       NULLIF(e.sha, '') AS commit_sha,
       right(c.output, 4000) AS "output_tail!"
  FROM launch.tree_checks c
  LEFT JOIN LATERAL (
        SELECT f.payload ->> 'sha' AS sha
          FROM launch.fleet_events f
         WHERE f.run_id = $1
           AND f.kind = 'check_finished'
           AND f.payload ->> 'receipt_id' = c.id::text
         ORDER BY f.id DESC
         LIMIT 1
       ) e ON true
 WHERE (c.run_id = $1 OR starts_with(c.run_id, $1 || '#'))
   AND c.started_at >= $2
 ORDER BY c.id DESC
 LIMIT $3
