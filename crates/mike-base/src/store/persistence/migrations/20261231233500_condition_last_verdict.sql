-- #1085: why a plain-words condition did or did not hold was only logged. Its last verdict now
-- stays on the row, so a wrong or missed wake-up can be looked up afterwards.
--
-- Every change is additive: a binary older than this migration keeps serving.

SET LOCAL lock_timeout = '10s';

ALTER TABLE launch.conditions ADD COLUMN IF NOT EXISTS last_verdict text
    CHECK (last_verdict IN ('holds', 'not_yet', 'unsure'));
ALTER TABLE launch.conditions ADD COLUMN IF NOT EXISTS last_verdict_reason text;
ALTER TABLE launch.conditions ADD COLUMN IF NOT EXISTS last_verdict_at timestamptz;

COMMENT ON COLUMN launch.conditions.last_verdict IS 'words kind: what the judge last said about the text: holds, not_yet or unsure. NULL until it was judged.';
COMMENT ON COLUMN launch.conditions.last_verdict_reason IS 'words kind: the judge''s one sentence on what in the turns decided the last verdict.';
COMMENT ON COLUMN launch.conditions.last_verdict_at IS 'words kind: when the last verdict was given.';
