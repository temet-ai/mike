-- #718: a supply says which words of a lesson a request carried, where, and whether one decision is known to
-- have sent them. Rows from before stay NULL and are never filled in: what they carried was not kept.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.supplied_items
    ADD COLUMN IF NOT EXISTS lesson_revision integer,
    ADD COLUMN IF NOT EXISTS given_at text,
    ADD COLUMN IF NOT EXISTS decision_known boolean;
ALTER TABLE memory.supplied_items
    DROP CONSTRAINT IF EXISTS supplied_items_given_at_check,
    ADD CONSTRAINT supplied_items_given_at_check
        CHECK (given_at IN ('prompt', 'step')) NOT VALID,
    DROP CONSTRAINT IF EXISTS supplied_items_known_decision_check,
    ADD CONSTRAINT supplied_items_known_decision_check
        CHECK (decision_known IS NOT TRUE
               OR (decision_attempt IS NOT NULL AND lesson_revision IS NOT NULL AND chance IS NOT NULL))
        NOT VALID;

COMMENT ON COLUMN memory.supplied_items.lesson_revision IS
    'The revision of the lesson whose words the request carried. NULL when the words match no revision mike knows, on other kinds, and on rows older than the column.';
COMMENT ON COLUMN memory.supplied_items.given_at IS
    'Whether the lesson came with a prompt or after a tool step, read from the request itself. NULL when the request does not show it.';
COMMENT ON COLUMN memory.supplied_items.decision_known IS
    'true: exactly one decision (decision_attempt) is known to have sent these very words for this place, with this chance. false: no decision was involved (chance 1), or it cannot be told which one (chance NULL). NULL: a row from before the column. Learn from what a decision did only where it is true.';
