-- #465: memory-keeper declines a picked thread when the session already holds everything on it: no
-- entry by another session is newer than what the session last received or wrote itself. Those
-- declines are recorded with resolution 'session_current'.

ALTER TABLE memory.keeper_supplies
    DROP CONSTRAINT IF EXISTS keeper_supplies_resolution_check;

ALTER TABLE memory.keeper_supplies
    ADD CONSTRAINT keeper_supplies_resolution_check
    CHECK (resolution IN ('one', 'several', 'none', 'earlier', 'session_current'));

COMMENT ON COLUMN memory.keeper_supplies.resolution IS
    'one: a single thread was supplied. several: a short list of close threads. none: nothing was supplied. earlier: past sessions a past-pointing prompt may refer to (signals holds the query and references). session_current: the picked threads had no entry by another session newer than what this session last received or wrote, so nothing was supplied (signals holds the picks).';
