-- #718: a supply says which decision sent it. Until now a decision and its supply were matched by
-- session, lesson and time, and one supply could pass for the result of several decisions.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.supplied_items ADD COLUMN IF NOT EXISTS decision_attempt uuid;

CREATE INDEX IF NOT EXISTS idx_supplied_items_decision_attempt
    ON memory.supplied_items (decision_attempt) WHERE decision_attempt IS NOT NULL;

COMMENT ON COLUMN memory.supplied_items.decision_attempt IS
    'decisions.attempts.id of the decision that sent this item. NULL when none did or when it is not known. No foreign key: the attempt is written behind the answer, so the supply can come first.';
