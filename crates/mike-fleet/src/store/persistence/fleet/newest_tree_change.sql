SELECT max(seen_at) AS seen_at
  FROM launch.tree_changes
 WHERE run_id = $1
   AND path = ANY ($2::text[])
