SELECT t.state AS sha,
       CASE WHEN length(t.output) > 24000 THEN left(t.output, 12000) || right(t.output, 12000)
            ELSE t.output END AS output
  FROM launch.tree_checks t
 WHERE strpos(t.run_id, '#gate:') > 0
   AND t.state = ANY ($1)
   AND t.exit_code <> 0
   AND t.state_after = t.state
