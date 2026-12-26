-- One row per point, answerer and week of the decision. A decision with several labels counts once
-- in each rate: by the operator's label if there is one, else by the best writer's newest. A label drawn
-- from a verdict of mike's own model, and one whose writer nobody can prove, counts in no rate, only in
-- `writers`. The answerer is Jev for every
-- model of Jev's, else the model that was asked. `claude` is agreement with Claude, `events` the labels
-- from the operator, git, sessions and code, also those that say nothing about the point as a whole.
WITH calls AS (
    SELECT r.id, r.point, date_trunc('week', r.created_at)::date AS week, r.latency_ms,
           CASE WHEN r.model_requested LIKE '%typesafe/%' THEN 'jev' ELSE r.model_requested END
               AS answerer
      FROM decisions.records r
     WHERE r.created_at >= $1 AND r.mode IN ('on', 'shadow')
),
counted AS (
    SELECT c.point, c.answerer, c.week, count(*) AS calls,
           percentile_cont(0.5) WITHIN GROUP (ORDER BY c.latency_ms) AS latency_p50_ms
      FROM calls c
     GROUP BY c.point, c.answerer, c.week
),
labels AS (
    SELECT c.point, c.answerer, c.week, l.record_id, l.writer, l.not_by_jev,
           l.whole_point, l.is_right, l.label_source = 'sonnet_rejudge' AS judge_unsure,
           l.writer NOT IN ('our_model', 'unknown') AS counts,
           row_number() OVER (PARTITION BY l.record_id, l.whole_point, l.label_source = 'sonnet_rejudge'
                              ORDER BY l.writer IN ('our_model', 'unknown'), l.writer_rank,
                                       l.labelled_at DESC, l.label_source) AS place
      FROM decisions.labels l
      JOIN calls c ON c.id = l.record_id
     WHERE l.whole_point OR l.label_source = 'sonnet_rejudge'
        OR l.writer IN ('operator', 'git', 'session', 'code')
),
rated AS (
    SELECT point, answerer, week,
           count(*) FILTER (WHERE whole_point AND counts) AS labelled,
           count(*) FILTER (WHERE whole_point AND counts AND is_right) AS labelled_right,
           count(*) FILTER (WHERE whole_point AND not_by_jev) AS checked,
           count(*) FILTER (WHERE whole_point AND not_by_jev AND is_right) AS checked_right,
           count(*) FILTER (WHERE judge_unsure) AS unsure,
           count(*) FILTER (WHERE judge_unsure AND is_right) AS unsure_right
      FROM labels
     WHERE place = 1
     GROUP BY point, answerer, week
),
by_kind AS (
    SELECT point, answerer, week, kind, count(*) AS total, count(*) FILTER (WHERE is_right) AS "right"
      FROM (SELECT DISTINCT ON (record_id, kind) point, answerer, week, record_id, is_right,
                   CASE WHEN writer = 'claude' THEN 'claude' ELSE 'events' END AS kind
              FROM labels
             WHERE (writer = 'claude' AND whole_point)
                OR writer IN ('operator', 'git', 'session', 'code')
             ORDER BY record_id, kind, place) k
     GROUP BY point, answerer, week, kind
),
shares AS (
    SELECT point, answerer, week,
           jsonb_object_agg(kind, jsonb_build_object('right', "right", 'total', total)) AS shares
      FROM by_kind GROUP BY point, answerer, week
),
written AS (
    SELECT point, answerer, week, jsonb_object_agg(writer, n) AS writers
      FROM (SELECT point, answerer, week, writer, count(*) AS n
              FROM labels WHERE whole_point GROUP BY point, answerer, week, writer) w
     GROUP BY point, answerer, week
)
SELECT c.point, c.answerer, c.week, c.calls, c.latency_p50_ms,
       coalesce(w.writers, '{}'::jsonb) AS writers,
       coalesce(r.checked, 0) AS checked, coalesce(r.checked_right, 0) AS checked_right,
       coalesce(r.labelled, 0) AS labelled, coalesce(r.labelled_right, 0) AS labelled_right,
       coalesce(r.unsure, 0) AS unsure, coalesce(r.unsure_right, 0) AS unsure_right,
       coalesce(s.shares -> 'claude', '{"right": 0, "total": 0}'::jsonb) AS claude,
       coalesce(s.shares -> 'events', '{"right": 0, "total": 0}'::jsonb) AS events
  FROM counted c
  LEFT JOIN rated r USING (point, answerer, week)
  LEFT JOIN written w USING (point, answerer, week)
  LEFT JOIN shares s USING (point, answerer, week)
 ORDER BY c.point, c.answerer, c.week
