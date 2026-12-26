-- The model that answered before the present one, over its last 28 days at the point.
WITH last_call AS (
    SELECT r.model_requested AS model, r.created_at
      FROM decisions.records r
     WHERE r.point = $1 AND r.model_requested <> $2 AND r.mode IN ('on', 'shadow')
     ORDER BY r.created_at DESC LIMIT 1
)
SELECT l.model, count(*) AS calls,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY r.latency_ms)
           FILTER (WHERE r.latency_ms > 0 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS p50_ms,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY r.latency_ms)
           FILTER (WHERE r.latency_ms > 0 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS p95_ms,
       max(r.created_at) AS last_at
  FROM last_call l
  JOIN decisions.records r ON r.point = $1 AND r.model_requested = l.model
                          AND r.created_at >= l.created_at - interval '28 days'
                          AND r.mode IN ('on', 'shadow')
 GROUP BY l.model
