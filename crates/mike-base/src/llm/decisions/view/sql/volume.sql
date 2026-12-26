-- Times are of the calls that reached the point's present model, those that failed or timed out included.
-- An earlier model cannot hide it, and a call that was turned away before it was sent took no time.
SELECT r.point,
       count(*) AS asked,
       count(*) FILTER (WHERE r.outcome = 'ok') AS answered,
       count(*) FILTER (WHERE r.mode = 'on' AND r.applied IS NOT NULL AND r.applied <> 'none') AS applied,
       count(*) FILTER (WHERE r.outcome = 'timeout') AS timeouts,
       count(*) FILTER (WHERE r.outcome LIKE 'refused\_%' OR r.outcome = 'no_key') AS refused,
       count(*) FILTER (WHERE r.outcome NOT IN ('ok', 'timeout', 'no_key')
                          AND r.outcome NOT LIKE 'refused\_%') AS errors,
       count(*) FILTER (WHERE r.model_requested = now_at.model AND r.latency_ms > 0
                                 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS timed,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY r.latency_ms)
           FILTER (WHERE r.model_requested = now_at.model AND r.latency_ms > 0
                                 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS p50_ms,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY r.latency_ms)
           FILTER (WHERE r.model_requested = now_at.model AND r.latency_ms > 0
                                 AND r.outcome NOT LIKE 'refused\_%' AND r.outcome <> 'no_key') AS p95_ms
  FROM decisions.records r
  JOIN unnest($2::text[], $3::text[]) AS now_at(point, model) ON now_at.point = r.point
 WHERE r.created_at >= $1 AND r.point = ANY($2) AND r.mode IN ('on', 'shadow')
 GROUP BY r.point
