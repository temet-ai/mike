-- How fit $1 went in real prompts since it was first tried, or since $2 when that is later, up to a minute
-- before $3, because a client reports a little later. One row per machine. Steps and the proxy route are no
-- prompts of a person's client and are left out.
-- The target is that of decisions.lesson_prompt_latency: the client had its answer within 600 ms of the prompt.
-- It is read from the newest 100 prompts of each machine in which the fit was worked out, or which did not get
-- that far: cut off, turned away, or without a trace. A prompt whose client told nothing was not in time. One
-- that was answered without choosing among lessons says nothing about the fit and only counts as served.
-- projected_*: prompts for which the fit had an answer of its own to every lesson. They are no measurement.
WITH since AS (
    SELECT greatest($2, min(t.observed_at)) AS at
      FROM decisions.lesson_prompt_timings t WHERE t.fit_tried = $1
),
prompts AS (
    SELECT seen.machine, t.request_id, t.observed_at, t.session_uuid, t.fit_us, t.server_outcome,
           t.client_outcome, t.prompt_ms, seen.prompt_in_time,
           t.fit_tried IS NOT DISTINCT FROM $1 AS tried, coalesce(t.fit_settles, false) AS settles,
           t.fit_tried IS NOT DISTINCT FROM $1 OR t.server_outcome IS DISTINCT FROM 'ok' AS counts
      FROM since
      JOIN decisions.lesson_prompt_timings t
        ON t.observed_at >= since.at AND t.observed_at < $3::timestamptz - interval '1 minute'
      JOIN decisions.lesson_prompt_latency seen ON seen.request_id = t.request_id
     WHERE t.client <> 'proxy' AND NOT t.at_step
),
placed AS (
    SELECT p.*, p.counts AND row_number() OVER (
               PARTITION BY p.machine, p.counts ORDER BY p.observed_at DESC, p.request_id) <= 100 AS newest
      FROM prompts p
)
SELECT machine, count(*) AS prompts,
       count(*) FILTER (WHERE tried) AS tried,
       percentile_disc(0.95) WITHIN GROUP (ORDER BY fit_us) FILTER (WHERE tried) AS cost_p95_us,
       count(*) FILTER (WHERE newest) AS newest,
       count(DISTINCT session_uuid) FILTER (WHERE newest) AS sessions,
       count(*) FILTER (WHERE newest AND prompt_in_time) AS in_time,
       count(*) FILTER (WHERE newest AND NOT prompt_in_time AND client_outcome IS NOT NULL) AS late,
       count(*) FILTER (WHERE newest AND client_outcome IS NULL) AS not_told,
       count(*) FILTER (WHERE newest AND server_outcome IS NULL) AS without_trace,
       count(*) FILTER (WHERE newest AND server_outcome = 'deadline') AS cut_off,
       percentile_disc(0.95) WITHIN GROUP (ORDER BY prompt_ms) FILTER (WHERE newest) AS told_p95_ms,
       count(*) FILTER (WHERE newest AND settles) AS projected_no_question,
       count(*) FILTER (WHERE newest AND settles AND NOT prompt_in_time) AS projected_no_question_when_late
  FROM placed
 GROUP BY machine
 ORDER BY machine
