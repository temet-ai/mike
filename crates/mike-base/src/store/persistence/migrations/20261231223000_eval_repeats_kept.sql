-- "What you keep saying" put the same pairs of messages to a model each time its result was older
-- than 15 minutes, and the page waited for the answers. The answer for a pair is now kept with the
-- two texts and the question it belongs to, and the last result is kept so that the page shows it at
-- once.
SET LOCAL lock_timeout = '2s';

CREATE TABLE eval.repeat_pair_answers (
    turn_a_id    bigint           NOT NULL REFERENCES memory.operator_turns (id) ON DELETE CASCADE,
    turn_b_id    bigint           NOT NULL REFERENCES memory.operator_turns (id) ON DELETE CASCADE,
    question_set text             NOT NULL,
    question     jsonb            NOT NULL,
    text_a       text             NOT NULL,
    text_b       text             NOT NULL,
    same         double precision CHECK (same BETWEEN 0 AND 1),
    record_id    bigint,
    answered_at  timestamptz      NOT NULL DEFAULT now(),
    PRIMARY KEY (turn_a_id, turn_b_id, question_set),
    CHECK (turn_a_id < turn_b_id)
);
CREATE INDEX idx_repeat_pair_answers_turn_b ON eval.repeat_pair_answers (turn_b_id);

COMMENT ON TABLE eval.repeat_pair_answers IS
    'Whether two messages of the operator ask for the same thing, as a model answered it. An answer counts for these two texts, in whatever turn they stand, until a text or the question changes.';
COMMENT ON COLUMN eval.repeat_pair_answers.question IS
    'The question as it was put to the model. Another question makes the answer invalid.';
COMMENT ON COLUMN eval.repeat_pair_answers.same IS
    'How sure the model is that both ask for the same thing. NULL when it was asked and gave no answer for this pair, so that it is not asked for ever.';
COMMENT ON COLUMN eval.repeat_pair_answers.record_id IS
    'decisions.records.id of the call that answered.';

CREATE TABLE eval.repeat_results (
    weeks         bigint      PRIMARY KEY CHECK (weeks BETWEEN 1 AND 52),
    result        jsonb,
    computed_at   timestamptz,
    claim         bigint      NOT NULL,
    claimed_until timestamptz,
    machine_uuid  uuid,
    CHECK ((result IS NULL) = (computed_at IS NULL))
);

COMMENT ON TABLE eval.repeat_results IS
    'The last result of GET /api/improvement/repeats for the number of weeks the page shows. The page is answered from it and a renewal runs behind.';
COMMENT ON COLUMN eval.repeat_results.claim IS
    'Counts the renewals. A renewal stores its result only while its own number is the newest, so one mike at a time does the work.';
COMMENT ON COLUMN eval.repeat_results.claimed_until IS
    'Until when the newest renewal may run. NULL once it has stored its result.';
COMMENT ON COLUMN eval.repeat_results.machine_uuid IS
    'The machine that claimed the newest renewal.';
