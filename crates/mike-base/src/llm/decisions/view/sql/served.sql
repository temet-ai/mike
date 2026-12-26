-- Answers that a fitted model really gave, per machine. A fit for lessons is named by its digest.
SELECT o.point, o.variant,
       CASE WHEN w.digest LIKE 'lesson\_selection:%' THEN 'applicable' ELSE i.axis END AS axis,
       coalesce(m.name, 'not recorded') AS machine,
       coalesce(w.artifact_id, substring(w.digest FROM '^lesson_selection:([0-9]+)$')::bigint) AS model,
       count(*) FILTER (WHERE a.asked_at >= $1) AS served, count(*) AS served_lately,
       max(a.asked_at) AS last_at
  FROM decisions.opportunities o
  JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
  JOIN decisions.attempt_answers w ON w.attempt_id = a.id AND w.method = 'learned' AND w.decides
  JOIN decisions.items i ON i.id = w.item_id
  LEFT JOIN projects.machines m ON m.machine_uuid = coalesce(a.machine_uuid, o.machine_uuid)
 WHERE o.first_asked_at >= $2 AND o.point = ANY($3)
 GROUP BY 1, 2, 3, 4, 5
 ORDER BY 1, 4, 2, 3, last_at DESC
