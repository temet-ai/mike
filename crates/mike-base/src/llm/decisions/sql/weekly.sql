-- One row per point, answerer and week of the decision. A decision with several labels counts once
-- in each rate: by the operator's label if there is one, else by the best writer's newest. A label drawn
-- from a verdict of mike's own model counts in no rate, only in `writers`. The answerer is Jev for every
-- model of Jev's, else the model that was asked. Of the labels that say nothing about the point as a
-- whole, only those of the turns the judge was unsure about are shown. The labels of a session that a
-- program drives count nowhere (#1088).
WITH calls AS (
    SELECT r.id, r.point, date_trunc('week', r.created_at)::date AS week, r.latency_ms,
           CASE WHEN r.model_requested LIKE '%typesafe/%' THEN 'jev' ELSE r.model_requested END
               AS answerer,
           EXISTS (SELECT 1 FROM sessions.sessions s
                    WHERE s.id = r.session_id
                      AND sessions.is_driven_by_a_program(s.launcher, s.cwd)) AS driven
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
           l.whole_point, l.is_right,
           row_number() OVER (PARTITION BY l.record_id, l.whole_point
                              ORDER BY l.writer_rank, l.labelled_at DESC, l.label_source) AS place
      FROM decisions.labels l
      JOIN calls c ON c.id = l.record_id
     WHERE NOT c.driven AND (l.whole_point OR l.label_source = 'sonnet_rejudge')
),
rated AS (
    SELECT point, answerer, week,
           count(*) FILTER (WHERE whole_point AND writer <> 'our_model') AS labelled,
           count(*) FILTER (WHERE whole_point AND writer <> 'our_model' AND is_right) AS labelled_right,
           count(*) FILTER (WHERE whole_point AND not_by_jev) AS checked,
           count(*) FILTER (WHERE whole_point AND not_by_jev AND is_right) AS checked_right,
           count(*) FILTER (WHERE NOT whole_point) AS unsure,
           count(*) FILTER (WHERE NOT whole_point AND is_right) AS unsure_right
      FROM labels
     WHERE place = 1
     GROUP BY point, answerer, week
),
written AS (
    SELECT point, answerer, week, jsonb_object_agg(writer, n) AS writers
      FROM (SELECT point, answerer, week, writer, count(*) AS n
              FROM labels WHERE whole_point GROUP BY point, answerer, week, writer) w
     GROUP BY point, answerer, week
)
SELECT c.point AS "point!", c.answerer AS "answerer!", c.week AS "week!", c.calls AS "calls!",
       c.latency_p50_ms AS "latency_p50_ms?",
       coalesce(w.writers, '{}'::jsonb) AS "writers!: Json<BTreeMap<String, i64>>",
       coalesce(r.checked, 0) AS "checked!", coalesce(r.checked_right, 0) AS "checked_right!",
       coalesce(r.labelled, 0) AS "labelled!", coalesce(r.labelled_right, 0) AS "labelled_right!",
       coalesce(r.unsure, 0) AS "unsure!", coalesce(r.unsure_right, 0) AS "unsure_right!"
  FROM counted c
  LEFT JOIN rated r USING (point, answerer, week)
  LEFT JOIN written w USING (point, answerer, week)
 ORDER BY c.point, c.answerer, c.week
