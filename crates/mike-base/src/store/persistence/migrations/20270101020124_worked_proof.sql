SET LOCAL lock_timeout = '2s';

-- The recorded requests are in order. Hold out the whole interval for evaluation.
-- A correction applies to a step the example used, not to unrelated work in the interval.
CREATE OR REPLACE FUNCTION memory.worked_proof(
    of_turn bigint, in_project bigint, steps bigint[])
RETURNS TABLE(session_id bigint)
LANGUAGE sql STABLE PARALLEL SAFE AS $$
    SELECT t.session_id
      FROM memory.operator_turns t
      JOIN sessions.sessions s ON s.id = t.session_id AND s.project_id = in_project
     WHERE t.id = of_turn AND t.project_id = in_project
       AND cardinality(steps) > 0
       AND (t.reaction IS NULL OR t.reaction NOT IN ('corrected', 'redirected'))
       AND NOT eval.has_seen_excluded(t.session_id, t.end_request_id, coalesce(t.closed_at, now()))
       AND NOT EXISTS (
           SELECT 1
             FROM memory.operator_turns part
             LEFT JOIN eval.turn_splits sp ON sp.operator_turn_id = part.id AND sp.split = 'holdout'
            WHERE part.session_id = t.session_id
              AND (part.id = t.id OR (part.start_request_id <= steps[cardinality(steps)]
                                      AND part.end_request_id >= steps[1]))
              AND (sp.operator_turn_id IS NOT NULL
                   OR (part.reaction IN ('corrected', 'redirected')
                       AND CASE WHEN part.start_request_id <= part.end_request_id
                                THEN int8range(part.start_request_id, part.end_request_id, '[]') @> ANY(steps)
                           END)))
$$;

CREATE OR REPLACE VIEW memory.worked_example_support AS
SELECT e.lesson_id, count(DISTINCT proof.session_id) AS sessions
  FROM memory.lesson_proposal_evidence e
  JOIN memory.lessons x ON x.id = e.lesson_id
  JOIN memory.lesson_sources src ON src.id = x.source_id AND src.code = 'worked_example'
 CROSS JOIN LATERAL memory.worked_proof(e.worked_turn_id, x.project_id, e.worked_request_ids) proof
 WHERE e.worked_independent
   AND x.topic ~ '^technique:[a-z0-9]+(-[a-z0-9]+)*$'
   AND x.archived_at IS NULL AND x.retired_at IS NULL
   AND (x.expires_at IS NULL OR x.expires_at > now())
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_shape_findings f
                    WHERE f.lesson_id = x.id AND f.resolution IS NULL)
   AND NOT EXISTS (
       SELECT 1
         FROM memory.lesson_relations r
         JOIN memory.lesson_relation_kinds rk ON rk.id = r.kind_id AND rk.code = 'contradicts'
         JOIN memory.lesson_relation_statuses rs ON rs.id = r.status_id AND rs.code <> 'rejected'
        WHERE x.id IN (r.from_lesson_id, r.to_lesson_id))
 GROUP BY e.lesson_id
HAVING bool_or(e.worked_turn_id = x.source_turn_id);

-- A changed proof can remove an offer without editing the lesson itself.
CREATE OR REPLACE FUNCTION memory.refresh_worked_proof()
RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (
        SELECT 1
          FROM memory.operator_turns t
          JOIN memory.lesson_proposal_evidence e ON e.worked_turn_id = t.id
         WHERE t.session_id = NEW.session_id AND e.worked_independent
           AND (t.id = NEW.id
                OR CASE WHEN NEW.start_request_id <= NEW.end_request_id
                       THEN int8range(NEW.start_request_id, NEW.end_request_id, '[]') @> ANY(e.worked_request_ids)
                  END))
    THEN
        UPDATE memory.change_generations
           SET generation = generation + 1, changed_at = now()
         WHERE name = 'lessons';
    END IF;
    RETURN NULL;
END;
$$;

CREATE OR REPLACE TRIGGER trg_worked_proof_reaction
    AFTER UPDATE OF reaction ON memory.operator_turns FOR EACH ROW
    WHEN (coalesce(OLD.reaction IN ('corrected', 'redirected'), false)
       <> coalesce(NEW.reaction IN ('corrected', 'redirected'), false))
    EXECUTE FUNCTION memory.refresh_worked_proof();

CREATE OR REPLACE TRIGGER trg_worked_proof_removed
    AFTER DELETE ON memory.lesson_proposal_evidence FOR EACH ROW
    WHEN (OLD.worked_independent)
    EXECUTE FUNCTION memory.bump_change_generation('lessons');

-- Only a holdout changes the proof. An update can also remove the last holdout.
CREATE OR REPLACE FUNCTION memory.refresh_worked_holdouts()
RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    touches_holdout boolean;
BEGIN
    SELECT EXISTS (SELECT 1 FROM changed_rows WHERE split = 'holdout') INTO touches_holdout;
    IF TG_OP = 'UPDATE' AND NOT touches_holdout THEN
        SELECT EXISTS (SELECT 1 FROM prior_splits WHERE split = 'holdout') INTO touches_holdout;
    END IF;
    IF touches_holdout THEN
        UPDATE memory.change_generations
           SET generation = generation + 1, changed_at = now()
         WHERE name = 'lessons';
    END IF;
    RETURN NULL;
END;
$$;

CREATE OR REPLACE TRIGGER trg_worked_proof_insert
    AFTER INSERT ON eval.turn_splits REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.refresh_worked_holdouts();
CREATE OR REPLACE TRIGGER trg_worked_proof_delete
    AFTER DELETE ON eval.turn_splits REFERENCING OLD TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.refresh_worked_holdouts();
CREATE OR REPLACE TRIGGER trg_worked_proof_update
    AFTER UPDATE ON eval.turn_splits REFERENCING OLD TABLE AS prior_splits NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.refresh_worked_holdouts();
CREATE OR REPLACE TRIGGER trg_worked_proof_truncate
    AFTER TRUNCATE ON eval.turn_splits
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation('lessons');
CREATE OR REPLACE TRIGGER trg_worked_proof_insert
    AFTER INSERT ON eval.population_exclusions REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('lessons');
CREATE OR REPLACE TRIGGER trg_worked_proof_delete
    AFTER DELETE ON eval.population_exclusions REFERENCING OLD TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('lessons');
CREATE OR REPLACE TRIGGER trg_worked_proof_update
    AFTER UPDATE ON eval.population_exclusions REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('lessons');
CREATE OR REPLACE TRIGGER trg_worked_proof_truncate
    AFTER TRUNCATE ON eval.population_exclusions
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation('lessons');
