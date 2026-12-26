SELECT run_id,
       started_at,
       executing_at,
       finished_at,
       exit_code
  FROM launch.tree_checks
 WHERE (run_id = $1 OR starts_with(run_id, $1 || '#'))
   AND $2 = ANY (askers)
 ORDER BY id DESC
