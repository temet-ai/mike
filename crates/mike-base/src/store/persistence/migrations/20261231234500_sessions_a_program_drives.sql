-- #1088: sessions in which every prompt is a program's: one of mike's jobs, an ask-kit question, a
-- script, or any session in a scratch folder that Claude Code makes for itself. The Rust rule is
-- session_state::origin::is_driven_by and session_state::kind::is_claude_scratch.
SET LOCAL lock_timeout = '5s';

CREATE OR REPLACE FUNCTION sessions.is_driven_by_a_program(launcher text, cwd text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT coalesce(launcher IN ('mike_job', 'ask_kit', 'other_program'), false)
        OR coalesce(cwd ~ '^(/private)?/tmp/claude-[0-9]+/|/\.claude/\.cache/tmp/claude-[0-9]+/', false)
$$;

COMMENT ON FUNCTION sessions.is_driven_by_a_program(text, text) IS
    'Whether a program types every prompt of a session with this launcher and folder. Decisions about what the operator said and did are not scored there, and none is drawn for a second answer.';

CREATE OR REPLACE FUNCTION sessions.a_program_drives(session_id bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT EXISTS (SELECT 1 FROM sessions.sessions s
                    WHERE s.id = $1 AND sessions.is_driven_by_a_program(s.launcher, s.cwd))
$$;

COMMENT ON FUNCTION sessions.a_program_drives(bigint) IS
    'sessions.is_driven_by_a_program for a stored session; false when there is none.';

-- The points that read the operator's words say nothing about him in such a session, so their labels
-- there count in no score. Labels of other points, such as whether a lesson fitted, stay.
CREATE OR REPLACE VIEW decisions.labels AS
SELECT o.record_id, r.point, r.created_at AS decided_at, o.label = 'right' AS is_right,
       o.label_source, o.writer,
       o.writer NOT IN ('jev', 'our_model', 'mixed', 'unknown') AS not_by_jev,
       coalesce(w.whole_point, true) AS whole_point,
       CASE o.writer
           WHEN 'operator' THEN 0
           WHEN 'git' THEN 1 WHEN 'session' THEN 1 WHEN 'code' THEN 1
           WHEN 'claude' THEN 2
           WHEN 'jev' THEN 4
           WHEN 'silence' THEN 5
           WHEN 'our_model' THEN 6
           ELSE 3
       END AS writer_rank,
       o.labelled_at
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id
  LEFT JOIN decisions.label_writers w ON w.label_source = o.label_source
 WHERE NOT EXISTS (SELECT 1 FROM decisions.retired_labels gone
                    WHERE gone.point = r.point AND gone.label_source = o.label_source)
   AND NOT (r.point IN ('turn_judge', 'correction_classifier', 'session_judge', 'directive',
                        'prod_detect')
            AND sessions.a_program_drives(r.session_id));

-- rule 'person': a person said that the operator typed this prompt, so no rule may file it otherwise.
ALTER TABLE prompt_kinds.classifications DROP CONSTRAINT IF EXISTS classifications_rule_check;
ALTER TABLE prompt_kinds.classifications ADD CONSTRAINT classifications_rule_check
    CHECK (rule IN ('a', 'c', 'envelope', 'session', 'person')) NOT VALID;
