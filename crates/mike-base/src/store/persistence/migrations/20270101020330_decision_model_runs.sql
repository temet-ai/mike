-- One row for each time mike's own decision model was trained: what it learned from, how often the
-- one in use and the new one were right on the same unseen cases, and whether the new one went live.
CREATE TABLE decisions.model_runs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name text CHECK (btrim(name) <> ''),
    went text NOT NULL CHECK (went IN ('live', 'kept', 'failed')),
    why text,
    examples jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(examples) = 'object'),
    scores jsonb NOT NULL DEFAULT '{}' CHECK (jsonb_typeof(scores) = 'object'),
    questions jsonb NOT NULL DEFAULT '[]' CHECK (jsonb_typeof(questions) = 'array'),
    started_at timestamptz,
    finished_at timestamptz NOT NULL DEFAULT now(),
    machine_uuid uuid,
    CHECK (went = 'failed' OR name IS NOT NULL)
);

COMMENT ON TABLE decisions.model_runs IS
    'The trainings of mike''s own decision model (#718), written by `mike decisions model-run` at the end of scripts/decision-model.';
COMMENT ON COLUMN decisions.model_runs.scores IS
    'before_test, before_labelled, after_test and after_labelled: right, cases, and always_the_same (always giving the commonest answer). test holds outcomes, labelled the cases several models agree on.';
COMMENT ON COLUMN decisions.model_runs.questions IS
    'For each question: set, question, cases, before, after and always_the_same.';
