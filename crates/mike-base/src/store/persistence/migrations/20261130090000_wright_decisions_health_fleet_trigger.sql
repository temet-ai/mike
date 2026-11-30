-- decisions_health judged a point silent when it made at least min_silent_calls decisions in the
-- window before and none in this one, as long as the turn-guard steerer had a resolved_correction
-- fire in the window. Turn-guard firing says nothing about whether a point's own trigger happened.
-- The fleet points run only while a fleet works, so on 2026-11-21 the check opened problem 34370
-- for fleet_commit_message, with no fleet run since 2026-11-19 (Wright finding 28, issue #476).
-- The turn-guard, verifier and monitor-over-sleep steerers were switched off on 2026-11-20, so
-- since then the gate has stayed shut and the branch has reported nothing.
--
-- The silence branch now judges only the points listed in params.fleet_points: the five
-- FLEET_POINTS and leaf_judge, problem_solver and needs_operator, which only fleet code asks. Their
-- trigger is a fleet at work, so a point is silent only when a fleet that ran in the window
-- recorded events in it. Every other point is driven by an event the check cannot see (session
-- turns, a steerer's evaluations, lesson and change events), so the silence branch leaves it out.
-- The failure and spend-ceiling branches still cover every point.
UPDATE wright.checks
   SET params = params || jsonb_build_object('fleet_points', jsonb_build_array(
                   'fleet_commit_message', 'fleet_effort', 'fleet_stop_check', 'fleet_triage',
                   'fleet_wake_check', 'leaf_judge', 'needs_operator', 'problem_solver')),
       expects = 'Every decision point that ran in the last day has calls that mostly succeed: failures under the share in params, no fleet point (params.fleet_points) that made at least min_silent_calls decisions in the window before silent in this one while fleets were at work, and no Jev call refused by the decisions daily spend ceiling',
       query = $q$WITH today AS (
    SELECT point,
           count(*) AS calls,
           count(*) FILTER (WHERE outcome <> 'ok') AS failures,
           count(*) FILTER (WHERE outcome = 'schema_error') AS schema_errors,
           count(*) FILTER (WHERE outcome LIKE 'refused_%' OR outcome = 'no_key') AS refused,
           sum(question_refusals) AS question_refusals,
           count(*) FILTER (WHERE mode = 'shadow') AS shadow,
           COALESCE(sum(cost_usd), 0) AS cost_usd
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
),
ceiling AS (
    SELECT count(*) FILTER (WHERE r.outcome = 'refused_spend') AS refused,
           COALESCE(sum(r.cost_usd), 0) AS spent_usd,
           count(DISTINCT r.point) FILTER (WHERE r.outcome = 'refused_spend') AS points
      FROM decisions.records r
     WHERE r.created_at >= date_trunc('day', now() AT TIME ZONE 'utc') AT TIME ZONE 'utc'
)
SELECT 'decisions'::text AS scope,
       t.point AS resource,
       jsonb_build_object('calls', t.calls, 'failures', t.failures,
                          'schema_errors', t.schema_errors, 'refused', t.refused,
                          'question_refusals', t.question_refusals, 'shadow', t.shadow,
                          'cost_usd', round(t.cost_usd::numeric, 6)) AS evidence
  FROM today t
 WHERE t.failures::float8 / t.calls > ($1->>'max_failure_share')::float8
UNION ALL
SELECT 'decisions'::text, b.point,
       jsonb_build_object('calls', 0, 'fleet_events', w.events, 'fleets', w.fleets,
                          'note', 'this fleet point made decisions in the window before and none in this one while fleets were at work')
  FROM before b CROSS JOIN fleet_work w
 WHERE NOT EXISTS (SELECT 1 FROM today t WHERE t.point = b.point) AND w.events > 0
UNION ALL
SELECT 'decisions'::text, 'daily_spend_ceiling',
       jsonb_build_object('refused_spend', c.refused, 'points_refused', c.points,
                          'spent_today_usd', round(c.spent_usd::numeric, 6),
                          'ceiling_usd', COALESCE((SELECT s.value FROM config.settings s
                                                    WHERE s.key = 'decisions.daily_spend_ceiling_usd'),
                                                  '5'::jsonb),
                          'note', 'the decisions daily spend ceiling was reached; every point took its off path')
  FROM ceiling c
 WHERE c.refused > 0
 LIMIT 200$q$,
       updated_at = now()
 WHERE name = 'decisions_health';
