-- #1137 gave a turn with no final answer and no reply the failure reason 'nothing_to_judge', but the
-- column's check still allowed only the first two reasons. Each such write was refused, so the turn
-- stayed in the judge queue. The old check allows a subset of the new one, so every stored row
-- already passes; NOT VALID leaves reading them to 20270101020266, under a lighter lock.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.operator_turns
    DROP CONSTRAINT IF EXISTS operator_turns_judge_failure_reason_check;

ALTER TABLE memory.operator_turns
    ADD CONSTRAINT operator_turns_judge_failure_reason_check
        CHECK (judge_failure_reason IN ('transient_exhausted', 'permanent', 'nothing_to_judge')) NOT VALID;

COMMENT ON COLUMN memory.operator_turns.judge_failure_reason IS
    'Why this turn has no verdict: transient_exhausted (retried after a backoff), permanent, or '
    'nothing_to_judge (no final answer and no reply; a reply makes it eligible again). NULL for a turn '
    'not judged yet or judged. A later verdict clears it.';
