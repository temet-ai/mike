-- #633: four checks over the states, each a bounded read through bounded::findings.
-- lease_without_live_holder: a worker role whose lease holder is down, whose loop stopped, or that
-- nobody holds (state.worker_roles). setting_machine_cannot_run: a setting in force that an up
-- machine, holding a role that needs it, cannot run, or that no up machine can run (the machine
-- probe's 'setting:<key>' capability rows). judged_after_end: a judge call made more than an hour
-- after its session ended (llm.calls joined to sessions.session_lifecycle). calls_without_session:
-- a model call by an actor that serves a session, made with no session (params.actors is
-- SESSION_ACTORS; a test keeps the two equal). A block sent twice is injection_repeats.
SET LOCAL lock_timeout = '2s';

INSERT INTO wright.checks (name, source, cadence, expects, probe, query, params, impact) VALUES
('lease_without_live_holder', 'workers', 'regular',
 'Every worker role that this build knows has a lease held by a machine that is up and whose loop for the role is alive, or is switched off or quiet on its schedule.',
 'sql',
 $q$SELECT 'lease'::text AS scope,
       r.role::text AS resource,
       jsonb_build_object(
           'holder', m.name,
           'holder_machine', r.holder_machine,
           'status', r.status,
           'heartbeat_age_secs', r.heartbeat_age_secs,
           'last_skip', r.last_skip) AS evidence
  FROM state.worker_roles r
  LEFT JOIN projects.machines m ON m.machine_uuid = r.holder_machine
 WHERE r.status IN ('holder_down', 'stopped', 'held_by_nobody')
 ORDER BY r.role
 LIMIT 200$q$,
 '{}', 8),
('setting_machine_cannot_run', 'workers', 'regular',
 'Every setting in force that names a model or provider can be run by each up machine that holds a role needing it, and by at least one up machine.',
 'sql',
 $q$WITH caps AS (
    SELECT n.name, n.roles, substr(c.key, 9) AS setting,
           (c.value->>'ok')::boolean AS ok, c.value->>'detail' AS detail
      FROM state.machine_now n
     CROSS JOIN LATERAL jsonb_each(n.capabilities) AS c(key, value)
     WHERE n.up AND c.key LIKE 'setting:%'
),
holder AS (
    SELECT setting || ' on ' || name AS resource,
           jsonb_build_object('setting', setting, 'machine', name, 'detail', detail) AS evidence
      FROM caps
     WHERE NOT ok
       AND roles && string_to_array(split_part(coalesce(detail, ''), ' | roles: ', 2), ',')
),
nobody AS (
    SELECT setting || ' on no machine' AS resource,
           jsonb_build_object('setting', setting, 'machines_reporting', count(*)) AS evidence
      FROM caps
     GROUP BY setting
    HAVING NOT bool_or(ok)
)
SELECT 'setting'::text AS scope, f.resource::text AS resource, f.evidence AS evidence
  FROM (SELECT * FROM holder UNION ALL SELECT * FROM nobody) f
 ORDER BY f.resource
 LIMIT 200$q$,
 '{}', 8),
('judged_after_end', 'sessions', 'regular',
 'No judge call is made for a session more than an hour after the session ended.',
 'sql',
 $q$SELECT 'session'::text AS scope,
       c.actor::text AS resource,
       jsonb_build_object(
           'calls', count(*),
           'sessions', count(DISTINCT c.session_id),
           'newest_call_id', max(c.id),
           'example_sessions', (array_agg(DISTINCT c.session_id))[1:5],
           'window_hours', ($1->>'window_hours')::int) AS evidence
  FROM llm.calls c
  JOIN sessions.session_lifecycle l ON l.session_id = c.session_id
 WHERE c.actor IN ('session_judge', 'turn_judge', 'session_end_judge', 'supply_verdict')
   AND c.created_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
   AND l.ended_at IS NOT NULL
   AND c.created_at > l.ended_at + interval '1 hour'
 GROUP BY c.actor
 ORDER BY count(*) DESC
 LIMIT 200$q$,
 '{"window_hours": 24}', 6),
('calls_without_session', 'sessions', 'regular',
 'Every model call made by an actor that serves a session carries that session.',
 'sql',
 $q$SELECT 'llm'::text AS scope,
       c.actor::text AS resource,
       jsonb_build_object(
           'calls', count(*),
           'newest_call_id', max(c.id),
           'window_hours', ($1->>'window_hours')::int) AS evidence
  FROM llm.calls c
 WHERE c.created_at >= now() - make_interval(hours => ($1->>'window_hours')::int)
   AND c.actor = ANY (ARRAY(SELECT jsonb_array_elements_text($1->'actors')))
   AND c.session_id IS NULL
 GROUP BY c.actor
 ORDER BY count(*) DESC
 LIMIT 200$q$,
 '{"window_hours": 24, "actors": ["text_origin", "turn_judge", "session_judge", "session_end_judge", "supply_verdict", "lesson_supply", "correction_classifier", "probe_session", "prod_detect", "label_prelabel", "criteria_contract", "ended_on", "rule_check", "steerer_checklist", "step_class", "criteria_source", "verifier_precheck", "turn_guard_precheck", "turn_guard", "turn_guard_label", "reply_label", "fleet_steerer", "note_gate", "directive", "wake_recheck", "weasel_after", "fleet_stop_check", "fleet_wake_check", "fleet_commit_message", "commit_message", "recall_topic", "roster_side_call", "rejudge", "eval"]}', 6)
ON CONFLICT (name) DO UPDATE
   SET cadence = EXCLUDED.cadence,
       query = EXCLUDED.query,
       expects = EXCLUDED.expects,
       params = EXCLUDED.params || wright.checks.params,
       updated_at = now();
