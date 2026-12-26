-- #719: the ask ledger keeps one kind per message. When the operator, a review or the turn verdict changed
-- it within the hour, the answer of the correction classifier was gone, and its effect counted as never
-- delivered: the same as when the operator had spoken first and the answer was never written. An answer
-- that stood and did harm could not be counted.
--
-- The classifier's own answer now stays beside the kind in force, as the keyword guess does.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.ask_ledger_entries
    ADD COLUMN judged_kind text,
    ADD COLUMN judged_at   timestamptz;

COMMENT ON COLUMN memory.ask_ledger_entries.judged_kind IS
'What the correction classifier wrote here, whatever the kind is now. NULL: it never wrote, because someone else had already decided, or the entry is from before this column.';
COMMENT ON COLUMN memory.ask_ledger_entries.judged_at IS
'When the correction classifier wrote judged_kind.';
