SELECT f.problem_id, COALESCE(array_agg(q.cause_id) FILTER (WHERE q.cause_id IS NOT NULL), '{}') AS cause_ids
  FROM wright.findings f
  JOIN wright.problems p ON p.id = f.problem_id
  LEFT JOIN wright.cause_queue q
    ON q.cause_id = ANY($2::bigint[])
   AND q.cause_id IS DISTINCT FROM p.cause_id
   AND q.finding_id IS NULL AND q.followup_id IS NULL AND NOT q.remedied
 WHERE f.id = $1 AND f.cause_established
 GROUP BY f.problem_id
