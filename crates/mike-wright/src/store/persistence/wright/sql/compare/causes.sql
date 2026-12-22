SELECT q.cause_id, q.check_name, left(q.resource, 300) AS resource, q.problems
  FROM wright.cause_queue q
 WHERE q.cause_id IS DISTINCT FROM $1::bigint
   AND q.finding_id IS NULL AND q.followup_id IS NULL AND NOT q.remedied
 ORDER BY q.pinned DESC, q.rank_priority DESC, q.cause_id
 LIMIT 200
