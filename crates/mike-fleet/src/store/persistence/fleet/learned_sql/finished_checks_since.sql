SELECT id,
       run_id,
       state,
       state_after,
       command,
       started_at,
       COALESCE(executing_at, started_at) AS "began_at!",
       finished_at,
       exit_code,
       CASE WHEN exit_code = 0 THEN ''
            WHEN length(output) > 24000 THEN left(output, 12000) || right(output, 12000)
            ELSE output END AS "output!"
  FROM launch.tree_checks
 WHERE started_at >= $1
   AND finished_at IS NOT NULL
   AND strpos(run_id, '#baseline:') = 0
 ORDER BY id
