SELECT t.project_id,
       p.project_path,
       ceil(EXTRACT(EPOCH FROM ($2::timestamptz - t.created_at)) / 604800)::bigint - 1 AS "weeks_ago!",
       count(*) AS "checks!",
       count(*) FILTER (WHERE f.finish_check = 'found') AS "finds!"
  FROM memory.turn_facts f
  JOIN memory.operator_turns t ON t.id = f.operator_turn_id
  JOIN projects.projects p ON p.id = t.project_id
 WHERE f.finish_check IS NOT NULL
   AND t.created_at >= $1
   AND t.created_at < $2
   AND ($3::bigint IS NULL OR t.project_id = $3)
 GROUP BY 1, 2, 3
 ORDER BY 1, 3
