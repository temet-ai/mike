-- Since 26 December 2026 mike's own model answers every decision point (#720). It costs nothing, needs
-- no key and never declines a question, so decisions_health loses the daily spend ceiling and the
-- no_key, cost and declined-question figures. A call is still counted as refused when the model was
-- busy with other background calls (refused_admission).
UPDATE wright.checks
   SET expects = 'Every decision point that ran in the last day has calls that mostly succeed: failures under the share in params, and no fleet point (params.fleet_points) that made at least min_silent_calls decisions in the window before silent in this one while fleets were at work',
       query = $q$WITH today AS (
    SELECT point,
           count(*) AS calls,
           count(*) FILTER (WHERE outcome <> 'ok') AS failures,
           count(*) FILTER (WHERE outcome = 'schema_error') AS schema_errors,
           count(*) FILTER (WHERE outcome LIKE 'refused_%') AS refused,
           count(*) FILTER (WHERE mode = 'shadow') AS shadow
      FROM decisions.records
     WHERE created_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
       AND mode IN ('shadow', 'on')
     GROUP BY point
),
before AS (
    SELECT point
      FROM decisions.records
     WHERE point = ANY (ARRAY(SELECT jsonb_array_elements_text(COALESCE($1->'fleet_points', '[]'::jsonb))))
       AND created_at >= now() - make_interval(hours => 2 * ($1->>'window_hours')::int)
       AND created_at < now() - make_interval(hours => ($1->>'window_hours')::int)
       AND mode IN ('shadow', 'on')
     GROUP BY point
    HAVING count(*) >= COALESCE(($1->>'min_silent_calls')::int, 20)
),
fleet_work AS (
    SELECT count(e.id) AS events, count(DISTINCT f.id) AS fleets
      FROM launch.fleets f
      JOIN launch.fleet_events e ON e.run_id = f.run_id
     WHERE f.started_at < now()
       AND (f.finished_at IS NULL
            OR f.finished_at >= now() - make_interval(hours => ($1->>'window_hours')::int))
       AND e.occurred_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
)
SELECT 'decisions'::text AS scope,
       t.point AS resource,
       jsonb_build_object('calls', t.calls, 'failures', t.failures,
                          'schema_errors', t.schema_errors, 'refused', t.refused,
                          'shadow', t.shadow) AS evidence
  FROM today t
 WHERE t.failures::float8 / t.calls > ($1->>'max_failure_share')::float8
UNION ALL
SELECT 'decisions'::text, b.point,
       jsonb_build_object('calls', 0, 'fleet_events', w.events, 'fleets', w.fleets,
                          'note', 'this fleet point made decisions in the window before and none in this one while fleets were at work')
  FROM before b CROSS JOIN fleet_work w
 WHERE NOT EXISTS (SELECT 1 FROM today t WHERE t.point = b.point) AND w.events > 0
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'decisions_health';
