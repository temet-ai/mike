SELECT o.point, o.eligibility AS kind, o.reason, count(*) AS times
  FROM decisions.opportunities o
 WHERE o.first_asked_at >= $1 AND o.point = ANY($2)
 GROUP BY o.point, o.eligibility, o.reason
UNION ALL
SELECT p.point, 'passed_over', p.reason, sum(p.times)::bigint
  FROM decisions.passed_over p
 WHERE p.day >= ($1::timestamptz AT TIME ZONE 'UTC')::date AND p.point = ANY($2)
 GROUP BY p.point, p.reason
