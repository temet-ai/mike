-- One local language model answers the questions now. The models that were fitted for each question on their
-- own, and what chose, compared, put in force and took them back, are gone from the code. The evidence they
-- learned from stays: it trains the one model. decisions.attempt_answers keeps every answer they gave, with the
-- number of the model that gave it, which names no row any more.
SET LOCAL lock_timeout = '10s';

DROP VIEW memory.lesson_fit_results;
DROP VIEW decisions.learning_in_force;
DROP VIEW decisions.lesson_comparison_scope;

DROP FUNCTION decisions.learning_artifact_stands(bigint);
DROP FUNCTION memory.lesson_fit_sees_excluded(bigint);

DROP TABLE memory.lesson_selection_evidence;
DROP TABLE memory.lesson_selection_fits;
DROP FUNCTION memory.digest_lesson_fit();

DROP TABLE decisions.learning_loads;
DROP TABLE decisions.learning_activations;
DROP TABLE decisions.learning_runs;
DROP TABLE decisions.learning_artifacts;
DROP TABLE decisions.learning_policies;
DROP TABLE decisions.learning_replays;

-- It woke the worker that fitted the models as soon as an example was written.
DROP TRIGGER trg_learning_examples_row_changed ON decisions.learning_examples;
DROP FUNCTION mike.notify_row_changed_learning_examples();

DELETE FROM config.settings WHERE key = 'decision_labels.fitted_models';
