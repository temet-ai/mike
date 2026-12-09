-- #634: the session-actors figure. One row per measure for the period [p_from, p_to). It reads
-- decisions.records (point, session_id) and llm.calls (role or actor, session_id), so a period
-- before llm.calls had an actor column reads the same way as one after. Calls of role 'decision'
-- are counted from decisions.records only, never twice.
--   calls_on_unattended_kinds: judge, lesson-supply and who-wrote-this calls on print, ask_kit,
--     wright_engineer, codex and agy sessions.
--   calls_after_quiet_day: the same calls made more than 24 h after the session's previous request.
--   turns_judged_twice: turns with more than one live verdict for one bundle, the first in the period.
--   lesson_questions_repeated_in_context: lesson_supply questions about a lesson already asked about
--     in the same session context.
--   session_calls_without_session: llm.calls rows whose actor acts on one session and that carry
--     no session. The actor list mirrors session_state::actors::SESSION_ACTORS.
--   max_calls_one_session_24h: the most calls made for one session on one UTC day.
--   daily_call_cap: the session_actors.daily_call_cap setting in force (500 when unset).
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION state.session_actor_figures(p_from timestamptz, p_to timestamptz)
RETURNS TABLE (measure text, value bigint)
LANGUAGE sql STABLE AS $$
WITH session_calls AS (
    SELECT r.session_id, r.created_at, r.point AS actor
      FROM decisions.records r
     WHERE r.created_at >= p_from AND r.created_at < p_to
       AND r.session_id IS NOT NULL
       AND r.outcome NOT LIKE 'refused%'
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
    SELECT sc.session_id, sc.created_at, s.kind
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
     WHERE p.previous < u.created_at - interval '24 hours'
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
per_day AS (
    SELECT count(*) AS calls
      FROM session_calls
     GROUP BY session_id, date_trunc('day', created_at AT TIME ZONE 'UTC')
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
               'prod_detect', 'label_prelabel', 'criteria_contract', 'ended_on', 'rule_check',
               'steerer_checklist', 'step_class', 'criteria_source', 'verifier_precheck',
               'turn_guard_precheck', 'turn_guard', 'turn_guard_label', 'reply_label',
               'fleet_steerer', 'note_gate', 'directive', 'wake_recheck', 'weasel_after',
               'fleet_stop_check', 'fleet_wake_check', 'fleet_commit_message', 'commit_message',
               'recall_topic', 'roster_side_call', 'rejudge', 'eval']))
UNION ALL
SELECT 'max_calls_one_session_24h', coalesce((SELECT max(calls) FROM per_day), 0)
UNION ALL
SELECT 'daily_call_cap',
       coalesce((SELECT (value #>> '{}')::bigint FROM config.settings
                  WHERE key = 'session_actors.daily_call_cap'), 500)
$$;

COMMENT ON FUNCTION state.session_actor_figures(timestamptz, timestamptz) IS
    'mike#634: what the parts that act on a session did in a period, one row per measure.';
