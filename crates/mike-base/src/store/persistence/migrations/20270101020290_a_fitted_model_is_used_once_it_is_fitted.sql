-- A fitted model used to be refused as soon as one example it had learned from was corrected,
-- withdrawn or read by a newer extractor. Examples are corrected every hour, so no model could stay
-- in use. A correction now leads to a new fit, and the model answers until that fit replaces it.
-- What still takes a model out at once is a session that was left out or deleted.
SET LOCAL lock_timeout = '10s';

CREATE OR REPLACE FUNCTION decisions.learning_artifact_stands(of_artifact bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH made AS MATERIALIZED (
        SELECT r.train_ids || r.calibration_ids AS ids
          FROM decisions.learning_runs r
         WHERE r.artifact_id = of_artifact
         ORDER BY r.id
         LIMIT 1
    ), sessions AS MATERIALIZED (
        SELECT DISTINCT e.session_id
          FROM made
          JOIN decisions.learning_examples e ON e.id = ANY(made.ids)
         WHERE e.session_id IS NOT NULL
    )
    SELECT EXISTS (SELECT 1 FROM made)
       AND NOT EXISTS (SELECT 1 FROM sessions s
                        WHERE NOT decisions.learning_session_stands(s.session_id))
$$;

COMMENT ON FUNCTION decisions.learning_artifact_stands(bigint) IS
    'Whether a fitted model may be used: no session it was trained or calibrated on has been left out or deleted. False for a model whose run is not known. Asked whenever a model is put in force, by whomever, and whenever a machine loads it. A corrected example does not take a model out: it leads to a new fit.';

UPDATE decisions.learning_policies SET min_class_examples = 5 WHERE min_class_examples > 5;

COMMENT ON COLUMN decisions.learning_policies.min_class_examples IS
    'The fewest examples of each of two answers to fit a model on. A model that is not sure enough of a case leaves it to today''s answer, so few examples cost coverage, not wrong answers.';
