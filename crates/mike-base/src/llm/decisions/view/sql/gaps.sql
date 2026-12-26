SELECT g.point, sum(g.lost)::bigint AS lost
  FROM decisions.capture_gaps g
 WHERE g.last_at >= $1 AND g.point = ANY($2)
 GROUP BY g.point
