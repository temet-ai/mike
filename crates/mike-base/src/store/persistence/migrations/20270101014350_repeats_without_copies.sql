-- #718: "What you keep saying" keeps no copy of the messages it compares.
--
-- An answer is kept so that the same two messages are not put to the model again. To recognise them, a digest
-- is enough. New answers have one in place of the text. Those from before keep their text and are found by it.
SET LOCAL lock_timeout = '2s';

ALTER TABLE eval.repeat_pair_answers
    ADD COLUMN digest_a text CHECK (digest_a ~ '^[0-9a-f]{64}$'),
    ADD COLUMN digest_b text CHECK (digest_b ~ '^[0-9a-f]{64}$'),
    ALTER COLUMN text_a DROP NOT NULL,
    ALTER COLUMN text_b DROP NOT NULL,
    ADD CONSTRAINT repeat_pair_answers_text_or_digest
        CHECK (num_nonnulls(text_a, digest_a) = 1 AND num_nonnulls(text_b, digest_b) = 1);

COMMENT ON COLUMN eval.repeat_pair_answers.digest_a IS
    'decisions.learning_text_digest of the first message as it was judged. NULL: an older answer, whose message is in text_a.';
COMMENT ON COLUMN eval.repeat_pair_answers.digest_b IS
    'The same for the second message.';
