SELECT r.question_set, coalesce(r.served_model, r.model_requested) AS model, count(*) AS calls,
       count(*) FILTER (WHERE r.outcome = 'ok') AS answered,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY r.latency_ms)
           FILTER (WHERE r.latency_ms > 0 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS p50_ms,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY r.latency_ms)
           FILTER (WHERE r.latency_ms > 0 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS p95_ms,
       min(r.created_at) AS first_at, max(r.created_at) AS last_at
  FROM decisions.records r
 WHERE r.point = $1 AND r.created_at >= $2 AND r.mode IN ('on', 'shadow')
 GROUP BY 1, 2
 ORDER BY last_at DESC, 1, 2
