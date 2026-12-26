-- The counts are of every attempt. The times are of the point's present model, waiting included, over the
-- same calls as in volume.sql, so the two can be compared.
WITH now_at AS (
    SELECT p.point, n.model
      FROM unnest($2::text[]) AS p(point)
      LEFT JOIN LATERAL (
           SELECT r.model_requested AS model
             FROM decisions.records r
            WHERE r.point = p.point AND r.mode IN ('on', 'shadow')
            ORDER BY r.created_at DESC LIMIT 1) n ON true
)
SELECT o.point,
       count(*) FILTER (WHERE a.origin IN ('reused', 'kept')) AS reused,
       count(*) FILTER (WHERE a.record_id IS NULL AND a.answerer LIKE 'local/learned%') AS by_fit,
       count(*) FILTER (WHERE a.outcome = 'breaker_open') AS breaker_open,
       count(*) FILTER (WHERE a.outcome = 'cancelled') AS cancelled,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY a.took_ms)
           FILTER (WHERE a.origin = 'fresh' AND a.answerer = now_at.model AND a.took_ms > 0
                      AND a.outcome <> 'refused') AS p50_ms,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY a.took_ms)
           FILTER (WHERE a.origin = 'fresh' AND a.answerer = now_at.model AND a.took_ms > 0
                      AND a.outcome <> 'refused') AS p95_ms
  FROM decisions.opportunities o
  JOIN now_at USING (point)
  JOIN decisions.attempts a ON a.opportunity_id = o.id AND a.role = 'active'
 WHERE o.first_asked_at >= $1 AND o.point = ANY($2)
 GROUP BY o.point
