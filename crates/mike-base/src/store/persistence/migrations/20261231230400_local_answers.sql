-- #719: what a small local model answered to the turn judge's question, on the same stored turns.
-- The answers have a table of their own because every reader of decisions.records takes a row there
-- for a call to Jev.
SET LOCAL lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS decisions.local_answers (
    id          bigint           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    record_id   bigint           NOT NULL REFERENCES decisions.records (id) ON DELETE RESTRICT,
    question    text             NOT NULL CHECK (btrim(question) <> ''),
    model       text             NOT NULL CHECK (btrim(model) <> ''),
    yes         boolean,
    probability double precision CHECK (probability BETWEEN 0 AND 1),
    latency_ms  integer          NOT NULL CHECK (latency_ms >= 0),
    error       text,
    answered_at timestamptz      NOT NULL DEFAULT now(),
    CONSTRAINT local_answers_one_per_question UNIQUE (record_id, question, model),
    CONSTRAINT local_answers_answer_or_error CHECK (
        (error IS NULL AND yes IS NOT NULL AND probability IS NOT NULL)
        OR (error IS NOT NULL AND yes IS NULL AND probability IS NULL))
);

COMMENT ON TABLE decisions.local_answers IS
    'What a model on one of the operator''s own machines answered to a yes/no question about a decision that Jev had already made, from the same stored facts. It is only compared with Jev: nothing acts on it. One row per decision, question and model, with either an answer or the error that says why there is none.';
COMMENT ON COLUMN decisions.local_answers.question IS
    'The question as it was put to the model, with what counts as yes and what counts as no.';
COMMENT ON COLUMN decisions.local_answers.probability IS
    'The probability of yes among the two answers yes and no. The answer is yes from 0.5.';
COMMENT ON COLUMN decisions.local_answers.latency_ms IS
    'How long the request took, in milliseconds, with the loading of the model when it was not loaded.';
