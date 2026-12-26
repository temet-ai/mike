-- The last 100 prompts of each machine whose client asked for lessons, those that failed or got none
-- included. Calls after a tool step are short when nothing is near, so they are counted apart.
WITH prompts AS (
    SELECT t.*, row_number() OVER (PARTITION BY t.machine, t.at_step
                                   ORDER BY t.observed_at DESC, t.request_id) AS place
      FROM decisions.lesson_prompt_latency t
     WHERE t.client <> 'proxy' AND t.observed_at >= $1
       AND t.observed_at < now() - interval '1 minute'
)
SELECT machine, at_step, count(*) AS prompts,
       count(*) FILTER (WHERE prompt_in_time) AS in_time,
       count(*) FILTER (WHERE server_outcome IS NULL OR client_outcome IS NULL) AS half_reported,
       count(*) FILTER (WHERE server_outcome IN ('deadline', 'busy')) AS skipped,
       coalesce(sum(offered) FILTER (WHERE prompt_in_time), 0)::bigint AS lessons_in_time,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY prompt_ms) AS p50_ms,
       percentile_cont(0.95) WITHIN GROUP (ORDER BY prompt_ms) AS p95_ms,
       max(observed_at) AS last_at
  FROM prompts
 WHERE place <= 100
 GROUP BY machine, at_step
 ORDER BY at_step, machine
