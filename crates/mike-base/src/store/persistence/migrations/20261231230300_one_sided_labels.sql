-- #1027: a label source that can only say right, or only say wrong, does not count in a point's rate,
-- and a label that nobody gave has the writer silence and not operator.
SET LOCAL lock_timeout = '5s';

-- The locks are taken in the order the running mikes take them: a reader of the view locks the view and
-- then its tables, and an insert locks outcomes and then label_writers. The other order can deadlock.
CREATE OR REPLACE VIEW decisions.labels AS
SELECT o.record_id, r.point, r.created_at AS decided_at, o.label = 'right' AS is_right,
       o.label_source, o.writer,
       o.writer NOT IN ('jev', 'mixed', 'unknown') AS not_by_jev,
       coalesce(w.whole_point, true) AS whole_point,
       CASE o.writer
           WHEN 'operator' THEN 0
           WHEN 'git' THEN 1 WHEN 'session' THEN 1 WHEN 'code' THEN 1
           WHEN 'claude' THEN 2
           WHEN 'jev' THEN 4
           WHEN 'silence' THEN 5
           ELSE 3
       END AS writer_rank,
       o.labelled_at
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id
  LEFT JOIN decisions.label_writers w ON w.label_source = o.label_source
 WHERE NOT EXISTS (SELECT 1 FROM decisions.retired_labels gone
                    WHERE gone.point = r.point AND gone.label_source = o.label_source);

COMMENT ON VIEW decisions.labels IS
    'The labels of every decision point, without the retired sources. A point''s labels that Jev did not write: WHERE point = ... AND not_by_jev AND whole_point. Where one label per decision is wanted, take the lowest writer_rank, then the newest: the operator''s own label counts before any other, whenever it was written, and silence after all. whole_point is false for a source that can only say right, can only say wrong, or labels only calls that are harder or easier than the rest.';

ALTER TABLE decisions.outcomes DROP CONSTRAINT IF EXISTS outcomes_writer_check;
ALTER TABLE decisions.outcomes ADD CONSTRAINT outcomes_writer_check CHECK (writer = ANY (ARRAY[
    'operator', 'git', 'session', 'code', 'claude', 'jev', 'silence', 'mixed', 'unknown']));

ALTER TABLE decisions.label_writers ADD COLUMN IF NOT EXISTS silent_label text;

UPDATE decisions.label_writers SET whole_point = false
 WHERE label_source IN ('message_anchor', 'thread_kept_moving', 'lesson_operator_verdict',
                        'operator_merge', 'operator_status_change');
UPDATE decisions.label_writers SET silent_label = 'right' WHERE label_source = 'lesson_operator_verdict';
UPDATE decisions.label_writers SET silent_label = 'wrong'
 WHERE label_source IN ('operator_merge', 'operator_status_change');
UPDATE decisions.label_writers SET writer = 'session' WHERE label_source = 'later_operator_turns';

ALTER TABLE decisions.label_writers DROP CONSTRAINT IF EXISTS label_writers_silence_is_one_sided;
ALTER TABLE decisions.label_writers ADD CONSTRAINT label_writers_silence_is_one_sided
    CHECK (silent_label IS NULL OR NOT whole_point);

COMMENT ON COLUMN decisions.label_writers.silent_label IS
    'The label this source gives when nobody did anything in the time it waits: right for a lesson nobody archived in 7 days, wrong for a merge nobody made, or a thread nobody closed, in 14. Such a label gets the writer silence. The source''s own writer can then only say the other thing, so whole_point is false.';

COMMENT ON COLUMN decisions.label_writers.whole_point IS
    'False for a source that says nothing about the point as a whole, because it can only say right, can only say wrong, or labels only calls that are harder or easier than the rest: sonnet_rejudge the turns Jev was unsure about (#710), message_anchor the messages whose text settles the answer. Its labels are left out of the point''s right-rate and label counts.';

CREATE OR REPLACE FUNCTION decisions.fill_label_writer()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.writer IS NULL THEN
        SELECT CASE WHEN w.silent_label = NEW.label THEN 'silence' ELSE w.writer END
          INTO NEW.writer
          FROM decisions.label_writers w WHERE w.label_source = NEW.label_source;
        NEW.writer := coalesce(NEW.writer, 'unknown');
    END IF;
    RETURN NEW;
END $$;

UPDATE decisions.outcomes o
   SET writer = CASE WHEN w.silent_label = o.label THEN 'silence' ELSE w.writer END
  FROM decisions.label_writers w
 WHERE w.label_source = o.label_source
   AND (w.silent_label = o.label OR w.label_source = 'later_operator_turns');

COMMENT ON COLUMN decisions.outcomes.writer IS
    'Who wrote the label. An insert that leaves it out gets silence when the label is its source''s silent_label in decisions.label_writers, else the writer named there. silence: nobody did anything in the time the source waits. mixed: verdicts of several writers, or a lesson that mike''s own lesson check retired. unknown: the source has no writer.';

-- text_origin is asked no more (#361), so neither the figures of the parts that act on a session nor
-- Wright's calls_without_session name it. Every other measure and actor is as 20261231218000 and
-- 20261231212602 wrote them.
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
                        'lesson_supply')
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
               'turn_judge', 'session_judge', 'session_end_judge',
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
   SET params = jsonb_set(params, '{actors}', (params -> 'actors') - 'text_origin'),
       updated_at = now()
 WHERE name = 'calls_without_session' AND params ? 'actors';
