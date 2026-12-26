WITH calls AS (
    SELECT r.machine_uuid, coalesce(r.served_model, r.model_requested) AS model, r.outcome,
           r.latency_ms, r.created_at
      FROM decisions.records r
     WHERE r.point = $1 AND r.created_at >= $2 AND r.mode IN ('on', 'shadow')
)
SELECT coalesce(m.name, 'not recorded') AS machine, c.model, count(*) AS calls,
       count(*) FILTER (WHERE c.outcome = 'ok') AS answered,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY c.latency_ms)
           FILTER (WHERE c.latency_ms > 0 AND c.outcome NOT LIKE 'refused\_%' AND c.outcome <> 'no_key') AS p50_ms,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY c.latency_ms)
           FILTER (WHERE c.latency_ms > 0 AND c.outcome NOT LIKE 'refused\_%' AND c.outcome <> 'no_key') AS p95_ms,
       max(c.created_at) AS last_at
  FROM calls c
  LEFT JOIN projects.machines m USING (machine_uuid)
 GROUP BY 1, 2
 ORDER BY 1, last_at DESC, 2
