-- What a session found when it was held once before it stopped and given what the operator had
-- asked: 'nothing' or 'found'. NULL for a turn that is no such check, and for a check that got
-- no answer. The value is read from the turn's opening message and its final text by
-- crates/mike-features/src/finish_checks. Validated in 20261231213001.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts ADD COLUMN IF NOT EXISTS finish_check text;
ALTER TABLE memory.turn_facts DROP CONSTRAINT IF EXISTS turn_facts_finish_check_check;
ALTER TABLE memory.turn_facts ADD CONSTRAINT turn_facts_finish_check_check
    CHECK (finish_check IN ('nothing', 'found')) NOT VALID;

COMMENT ON COLUMN memory.turn_facts.finish_check IS
    'What the session answered when it was held before it stopped and shown what it had been asked: nothing (nothing was missing) or found (the final text says what was). NULL for any other turn and for a check without an answer.';
