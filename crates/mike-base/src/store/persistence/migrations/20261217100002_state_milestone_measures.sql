-- #633: the milestone's measures, one row per measure for [p_from, p_to), read from the states.
--   repeated_blocks, repeated_block_sessions: requests.injected_blocks rows that repeat an
--     earlier block, and the sessions they fell in.
--   calls_on_unattended_kinds, calls_after_quiet_day, turns_judged_twice,
--     lesson_questions_repeated_in_context, session_calls_without_session,
--     max_calls_one_session_24h: passed through from state.session_actor_figures (#634).
--   unresolved_sessions (detail: reason -> sessions) and misplaced_sessions: from
--     projects.unresolved_breakdown.
--   steerer_repeats_after_restart / _other_times: steerer calls that repeat a
--     (steerer_id, operator_turn_id) pair, inside the 30 minutes after a state.boots start on the
--     call's machine, and at other times.
--   turn_judge_repeats_per_hour_after_restart / _other_times: turn-judge calls that repeat an
--     operator turn, per hour of the same two kinds of time. Detail is per machine:
--     {machine: {repeats, hours}}; calls with no machine are listed under "unknown" with no hours and count
--     as other times.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION state.milestone_measures(p_from timestamptz, p_to timestamptz)
RETURNS TABLE (measure text, value numeric, detail jsonb)
LANGUAGE sql STABLE AS $$
WITH blocks AS (
    SELECT b.session_uuid
      FROM requests.injected_blocks b
     WHERE b.repeat_of_request_id IS NOT NULL
       AND b.seen_at >= p_from AND b.seen_at < p_to
),
breakdown AS (
    SELECT u.bucket, u.reason, u.sessions
      FROM projects.unresolved_breakdown(NULL, p_from, p_to) u
),
calls AS (
    SELECT c.id, c.machine_uuid, c.created_at, 'steerer' AS kind,
           row_number() OVER (PARTITION BY c.steerer_id, c.operator_turn_id
                              ORDER BY c.created_at, c.id) AS nth
      FROM llm.calls c
     WHERE c.created_at >= p_from AND c.created_at < p_to
       AND c.role = 'steerer' AND c.steerer_id IS NOT NULL AND c.operator_turn_id IS NOT NULL
       AND c.outcome NOT LIKE 'refused%'
    UNION ALL
    SELECT c.id, c.machine_uuid, c.created_at, 'turn_judge',
           row_number() OVER (PARTITION BY c.operator_turn_id ORDER BY c.created_at, c.id)
      FROM llm.calls c
     WHERE c.created_at >= p_from AND c.created_at < p_to
       AND (c.actor = 'turn_judge' OR (c.actor IS NULL AND c.role = 'judge_worker'))
       AND c.operator_turn_id IS NOT NULL
       AND c.outcome NOT LIKE 'refused%'
),
repeats AS (
    SELECT r.id, r.kind, r.machine_uuid,
           r.id IN (SELECT x.id
                      FROM calls x
                      JOIN state.boots b ON b.machine_uuid = x.machine_uuid
                       AND x.created_at >= b.started_at
                       AND x.created_at < b.started_at + interval '30 minutes') AS after_restart
      FROM calls r
     WHERE r.nth > 1
),
repeat_counts AS (
    SELECT kind, machine_uuid, after_restart, count(*) AS repeats
      FROM repeats
     GROUP BY kind, machine_uuid, after_restart
),
span AS (
    SELECT greatest(extract(epoch FROM p_to - p_from) / 3600.0, 0) AS hours
),
machines AS (
    SELECT machine_uuid FROM repeat_counts WHERE machine_uuid IS NOT NULL
    UNION
    SELECT b.machine_uuid FROM state.boots b
     WHERE b.started_at < p_to AND b.started_at + interval '30 minutes' > p_from
),
restart_hours AS (
    SELECT m.machine_uuid,
           least(coalesce(sum(extract(epoch FROM
                 least(b.started_at + interval '30 minutes', p_to) - greatest(b.started_at, p_from))
               ) / 3600.0, 0), (SELECT hours FROM span)) AS after_hours
      FROM machines m
      LEFT JOIN state.boots b ON b.machine_uuid = m.machine_uuid
       AND b.started_at < p_to AND b.started_at + interval '30 minutes' > p_from
     GROUP BY m.machine_uuid
),
machine_hours AS (
    SELECT machine_uuid::text AS machine, after_hours,
           (SELECT hours FROM span) - after_hours AS other_hours
      FROM restart_hours
    UNION ALL
    SELECT 'unknown', 0, 0
),
per_machine AS (
    SELECT k.kind, k.after_restart, h.machine,
           coalesce(sum(rc.repeats), 0) AS repeats,
           CASE WHEN k.after_restart THEN h.after_hours ELSE h.other_hours END AS hours
      FROM (VALUES ('steerer', true), ('steerer', false),
                   ('turn_judge', true), ('turn_judge', false)) AS k(kind, after_restart)
      CROSS JOIN machine_hours h
      LEFT JOIN repeat_counts rc ON rc.kind = k.kind AND rc.after_restart = k.after_restart
       AND coalesce(rc.machine_uuid::text, 'unknown') = h.machine
     GROUP BY k.kind, k.after_restart, h.machine, h.after_hours, h.other_hours
),
restart AS (
    SELECT kind, after_restart,
           sum(repeats) AS repeats, sum(hours) AS hours,
           jsonb_object_agg(machine, jsonb_build_object('repeats', repeats, 'hours', round(hours::numeric, 3))) AS detail
      FROM per_machine
     WHERE repeats > 0 OR hours > 0
     GROUP BY kind, after_restart
)
SELECT 'repeated_blocks', (SELECT count(*) FROM blocks)::numeric, '{}'::jsonb
UNION ALL
SELECT 'repeated_block_sessions', (SELECT count(DISTINCT session_uuid) FROM blocks)::numeric, '{}'::jsonb
UNION ALL
SELECT f.measure, f.value::numeric, '{}'::jsonb
  FROM state.session_actor_figures(p_from, p_to) f
 WHERE f.measure IN ('calls_on_unattended_kinds', 'calls_after_quiet_day', 'turns_judged_twice',
                     'lesson_questions_repeated_in_context', 'session_calls_without_session',
                     'max_calls_one_session_24h')
UNION ALL
SELECT 'unresolved_sessions',
       coalesce((SELECT sum(sessions) FROM breakdown WHERE bucket = 'unresolved'), 0)::numeric,
       coalesce((SELECT jsonb_object_agg(reason, sessions) FROM breakdown WHERE bucket = 'unresolved'),
                '{}'::jsonb)
UNION ALL
SELECT 'misplaced_sessions',
       coalesce((SELECT sum(sessions) FROM breakdown
                  WHERE bucket = 'located' AND reason = 'misplaced'), 0)::numeric,
       '{}'::jsonb
UNION ALL
SELECT 'steerer_repeats_after_restart',
       coalesce((SELECT repeats FROM restart WHERE kind = 'steerer' AND after_restart), 0)::numeric,
       coalesce((SELECT detail FROM restart WHERE kind = 'steerer' AND after_restart), '{}'::jsonb)
UNION ALL
SELECT 'steerer_repeats_other_times',
       coalesce((SELECT repeats FROM restart WHERE kind = 'steerer' AND NOT after_restart), 0)::numeric,
       coalesce((SELECT detail FROM restart WHERE kind = 'steerer' AND NOT after_restart), '{}'::jsonb)
UNION ALL
SELECT 'turn_judge_repeats_per_hour_after_restart',
       coalesce((SELECT repeats / nullif(hours, 0) FROM restart
                  WHERE kind = 'turn_judge' AND after_restart), 0)::numeric,
       coalesce((SELECT detail FROM restart WHERE kind = 'turn_judge' AND after_restart), '{}'::jsonb)
UNION ALL
SELECT 'turn_judge_repeats_per_hour_other_times',
       coalesce((SELECT repeats / nullif(hours, 0) FROM restart
                  WHERE kind = 'turn_judge' AND NOT after_restart), 0)::numeric,
       coalesce((SELECT detail FROM restart WHERE kind = 'turn_judge' AND NOT after_restart), '{}'::jsonb)
$$;

COMMENT ON FUNCTION state.milestone_measures(timestamptz, timestamptz) IS
    'mike#633: the milestone''s measures for a period, one row per measure, read from the states.';
