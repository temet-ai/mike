SELECT state,
       exit_code,
       CASE WHEN length(output) > 24000 THEN left(output, 12000) || right(output, 12000)
            ELSE output END AS "output!",
       finished_at
  FROM launch.tree_checks
 WHERE run_id = $1
   AND command = $2
   AND id < $3
   AND finished_at IS NOT NULL
 ORDER BY id DESC
 LIMIT $4
