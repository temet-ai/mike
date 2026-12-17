-- scoped_work_stuck: an actor whose work is ready and not taken, held for hours, failing again and
-- again, asking the same twice, or storing nothing. state.actor_work decides what is a problem.
SET LOCAL lock_timeout = '2s';

INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, impact) VALUES
('scoped_work_stuck', 'workers', 'regular',
 'The work of every actor is taken within 30 minutes of being ready, is not held for over 6 hours, does not fail 8 times, does not ask the same again and stores what it finds.',
 'sql',
 $q$SELECT 'actor'::text AS scope,
       w.actor::text AS resource,
       jsonb_build_object(
           'problems', w.problems,
           'ready', w.ready,
           'refused', w.refused,
           'waiting', w.waiting,
           'oldest_ready_secs', w.oldest_ready_secs,
           'oldest_held_secs', w.oldest_held_secs,
           'most_attempts', w.most_attempts,
           'calls', w.calls,
           'repeated_calls', w.repeated_calls,
           'p95_secs', w.p95_secs,
           'last_useful_at', w.last_useful_at) AS evidence
  FROM state.actor_work w
 WHERE cardinality(w.problems) > 0
 ORDER BY w.position, w.actor
 LIMIT 200$q$,
 '{}', 6);
