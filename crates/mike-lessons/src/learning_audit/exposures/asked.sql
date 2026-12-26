WITH asked AS (
    SELECT r.composed #> '{verdict,situations}' AS situations,
           (r.composed #>> '{verdict,comes_up_at}')::float8 AS comes_up_at,
           c.pair -> 0 AS lesson
      FROM decisions.records r
      CROSS JOIN LATERAL jsonb_array_elements(
           CASE jsonb_typeof(r.composed #> '{verdict,chances}')
                WHEN 'array' THEN r.composed #> '{verdict,chances}' END) c(pair)
     WHERE r.point = 'lesson_supply'
       AND r.mode = 'on'
       AND r.outcome = 'ok'
       AND r.applied IN ('sent', 'held')
       AND r.session_id IS NOT NULL
       AND r.created_at >= $1 AND r.created_at < $2
)
SELECT count(*) AS lessons,
       count(*) FILTER (WHERE met.score IS NULL) AS situation_not_recorded,
       count(*) FILTER (WHERE met.score < asked.comes_up_at) AS situation_absent,
       count(*) FILTER (WHERE met.score >= asked.comes_up_at) AS situation_came_up
  FROM asked
  LEFT JOIN LATERAL (
       SELECT (s.pair ->> 1)::float8 AS score
         FROM jsonb_array_elements(asked.situations) s(pair)
        WHERE s.pair -> 0 = asked.lesson
        LIMIT 1) met ON true
