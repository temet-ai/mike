SELECT e.variant, e.axis, e.target, e.writer, e.source, max(s.observes) AS observes, e.role,
       count(DISTINCT e.item_key) AS examples, count(DISTINCT e.group_key) AS groups,
       count(DISTINCT e.item_key) FILTER (WHERE e.incumbent IS NOT NULL) AS answered,
       count(DISTINCT e.item_key) FILTER (WHERE e.incumbent = e.target) AS answered_right,
       count(DISTINCT e.item_key) FILTER (WHERE e.incumbent IS NOT NULL AND e.decided_at >= $2)
           AS window_answered,
       count(DISTINCT e.item_key) FILTER (WHERE e.incumbent = e.target AND e.decided_at >= $2)
           AS window_answered_right,
       min(e.decided_at) AS first_at, max(e.decided_at) AS last_at
  FROM decisions.learning_evidence e
  LEFT JOIN decisions.learning_sources s
         ON s.point = e.point AND s.source = e.source AND s.axis IN (e.axis, '*')
 WHERE e.point = $1
 GROUP BY e.variant, e.axis, e.target, e.writer, e.source, e.role
 ORDER BY e.variant DESC, e.axis, e.target, e.writer, e.source
