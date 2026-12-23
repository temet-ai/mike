-- mike#793: the supply-verdict pass judges an item however long its session has been quiet, once,
-- so its calls on quiet and ended sessions are its work and not a fault. calls_after_quiet_day and
-- Wright's judged_after_end check no longer count them. Every other measure and actor is as
-- 20261231212600 and 20261217100003 wrote them.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION state.session_actor_figures(p_from timestamptz, p_to timestamptz)
RETURNS TABLE (measure text, value bigint)
LANGUAGE sql STABLE AS $$
WITH history AS MATERIALIZED (
    SELECT c.generation_id
      FROM llm.calls c
     WHERE c.role = 'decision' AND c.actor = 'supply_verdict_history'
       AND c.created_at >= p_from - interval '1 hour'
       AND c.created_at < p_to + interval '1 hour'
       AND c.generation_id IS NOT NULL
),
session_calls AS (
    SELECT r.session_id, r.created_at, r.point AS actor
      FROM decisions.records r
     WHERE r.created_at >= p_from AND r.created_at < p_to
       AND r.session_id IS NOT NULL
       AND r.outcome NOT LIKE 'refused%'
       AND NOT EXISTS (SELECT 1 FROM history h WHERE h.generation_id = r.generation_id)
    UNION ALL
    SELECT c.session_id, c.created_at,
           coalesce(c.actor, CASE c.role WHEN 'session_judge' THEN 'session_judge'
                                         WHEN 'judge_worker' THEN 'turn_judge'
                                         ELSE c.role END)
      FROM llm.calls c
     WHERE c.created_at >= p_from AND c.created_at < p_to
       AND c.session_id IS NOT NULL
       AND c.role <> 'decision'
       AND c.outcome NOT LIKE 'refused%'
),
unattended AS (
    SELECT sc.session_id, sc.created_at, sc.actor, s.kind
      FROM session_calls sc
      JOIN sessions.sessions s ON s.id = sc.session_id
     WHERE sc.actor IN ('session_judge', 'session_end_judge', 'turn_judge', 'supply_verdict',
                        'lesson_supply', 'text_origin')
),
quiet AS (
    SELECT count(*) AS calls
      FROM unattended u
      CROSS JOIN LATERAL (
            SELECT max(q.created_at) AS previous
              FROM requests.requests q
             WHERE q.session_id = u.session_id AND q.created_at <= u.created_at
           ) p
     WHERE u.actor <> 'supply_verdict'
       AND p.previous < u.created_at - interval '24 hours'
),
twice AS (
    SELECT v.operator_turn_id, v.bundle_id
      FROM memory.turn_verdicts v
     WHERE v.mode = 'live'
     GROUP BY v.operator_turn_id, v.bundle_id
    HAVING count(*) > 1 AND min(v.created_at) >= p_from AND min(v.created_at) < p_to
),
lesson_asks AS (
    SELECT r.session_id, coalesce(ctx.id, 0) AS context_id, k.lesson,
           row_number() OVER (PARTITION BY r.session_id, coalesce(ctx.id, 0), k.lesson
                              ORDER BY r.created_at, r.id) AS nth
      FROM decisions.records r
      CROSS JOIN LATERAL jsonb_object_keys(r.questions) AS k(lesson)
      LEFT JOIN LATERAL (
            SELECT c.id
              FROM state.session_contexts c
             WHERE c.session_id = r.session_id AND c.began_at <= r.created_at
             ORDER BY c.began_at DESC, c.id DESC
             LIMIT 1
           ) ctx ON true
     WHERE r.point = 'lesson_supply'
       AND r.session_id IS NOT NULL
       AND r.created_at >= p_from AND r.created_at < p_to
       AND jsonb_typeof(r.questions) = 'object'
),
rolling AS (
    SELECT a.created_at,
           count(*) OVER (PARTITION BY a.session_id ORDER BY a.created_at
                          RANGE BETWEEN interval '24 hours' PRECEDING AND CURRENT ROW) AS calls
      FROM llm.call_attempts a
     WHERE a.created_at >= p_from - interval '24 hours' AND a.created_at < p_to
       AND a.session_id IS NOT NULL
       AND (a.actor IS NULL
            OR a.actor NOT IN ('rejudge', 'eval', 'supply_verdict_history'))
)
SELECT 'calls_on_unattended_kinds',
       (SELECT count(*) FROM unattended
         WHERE kind IN ('print', 'ask_kit', 'wright_engineer', 'codex', 'agy'))
UNION ALL
SELECT 'calls_after_quiet_day', (SELECT calls FROM quiet)
UNION ALL
SELECT 'turns_judged_twice', (SELECT count(*) FROM twice)
UNION ALL
SELECT 'lesson_questions_repeated_in_context', (SELECT count(*) FROM lesson_asks WHERE nth > 1)
UNION ALL
SELECT 'session_calls_without_session',
       (SELECT count(*) FROM llm.calls c
         WHERE c.created_at >= p_from AND c.created_at < p_to
           AND c.session_id IS NULL
           AND c.actor = ANY (ARRAY[
               'text_origin', 'turn_judge', 'session_judge', 'session_end_judge',
               'supply_verdict', 'lesson_supply', 'correction_classifier', 'probe_session',
               'prod_detect', 'label_prelabel', 'reply_label', 'fleet_steerer', 'directive',
               'weasel_after', 'fleet_stop_check', 'fleet_wake_check', 'fleet_commit_message',
               'recall_topic', 'roster_side_call', 'rejudge', 'eval']))
UNION ALL
SELECT 'max_calls_one_session_24h',
       coalesce((SELECT max(calls) FROM rolling WHERE created_at >= p_from), 0)
UNION ALL
SELECT 'daily_call_cap',
       coalesce((SELECT (value #>> '{}')::bigint FROM config.settings
                  WHERE key = 'session_actors.daily_call_cap'), 500)
$$;

COMMENT ON FUNCTION state.session_actor_figures(timestamptz, timestamptz) IS
    'mike#634: what the parts that act on a session did in a period, one row per measure.';

UPDATE wright.checks
   SET query = replace(query,
                       $q$('session_judge', 'turn_judge', 'session_end_judge', 'supply_verdict')$q$,
                       $q$('session_judge', 'turn_judge', 'session_end_judge')$q$),
       expects = 'No session, turn or session-end judge call is made for a session more than an hour after the session ended.',
       updated_at = now()
 WHERE name = 'judged_after_end';
