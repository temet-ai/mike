SELECT o.point, e.consumer, e.action, count(*) AS recorded,
       count(*) FILTER (WHERE e.status = 'delivered') AS delivered,
       count(*) FILTER (WHERE e.status = 'not_delivered') AS not_delivered,
       count(*) FILTER (WHERE e.overridden_by IS NOT NULL) AS overridden,
       max(coalesce(e.delivered_at, e.decided_at)) AS last_at
  FROM decisions.opportunities o
  JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
  JOIN decisions.effects e ON e.attempt_id = a.id
 WHERE o.first_asked_at >= $1 AND o.point = ANY($2)
 GROUP BY o.point, e.consumer, e.action
 ORDER BY o.point, recorded DESC, e.consumer, e.action
