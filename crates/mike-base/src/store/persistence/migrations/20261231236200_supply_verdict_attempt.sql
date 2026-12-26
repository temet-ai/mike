-- #718: a stored supply verdict says which decision wrote it, so the effect of that decision is
-- confirmed by the row itself and not by when the row appeared.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.supplied_item_verdicts ADD COLUMN IF NOT EXISTS decision_attempt uuid;

CREATE INDEX IF NOT EXISTS idx_supplied_item_verdicts_decision_attempt
    ON memory.supplied_item_verdicts (decision_attempt) WHERE decision_attempt IS NOT NULL;

COMMENT ON COLUMN memory.supplied_item_verdicts.decision_attempt IS
    'decisions.attempts.id of the decision that wrote this verdict. NULL for a verdict of the model judge and for one written before 26 December 2026.';
