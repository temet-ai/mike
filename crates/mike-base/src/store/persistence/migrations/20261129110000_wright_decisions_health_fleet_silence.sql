-- decisions_health flagged the fleet_* decision points (fleet_commit_message, fleet_stop_check,
-- fleet_triage, fleet_wake, fleet_effort) as silent on any quiet day after a fleet day (Wright
-- finding 28, problem 34370). Those points decide only while a fleet runs, and the proof of
-- continued activity the silence branch uses (turn-guard corrections) says nothing about fleets.
-- A fleet_* point is now reported silent only when a fleet is running or started or finished in
-- the window.
UPDATE wright.checks
   SET query = replace(query,
                       $old$ WHERE NOT EXISTS (SELECT 1 FROM today t WHERE t.point = b.point) AND f.n > 0$old$,
                       $new$ WHERE NOT EXISTS (SELECT 1 FROM today t WHERE t.point = b.point) AND f.n > 0
   AND (b.point NOT LIKE 'fleet\_%'
        OR EXISTS (SELECT 1
                     FROM launch.fleets l
                    WHERE l.state IN ('starting', 'running', 'stopping')
                       OR l.started_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
                       OR l.finished_at >= now() - make_interval(hours => ($1->>'window_hours')::int)))$new$),
       expects = expects || '; a fleet_* point counts as silent only while a fleet is running or one started or finished in the window',
       updated_at = now()
 WHERE name = 'decisions_health'
   AND query NOT LIKE '%launch.fleets%';
