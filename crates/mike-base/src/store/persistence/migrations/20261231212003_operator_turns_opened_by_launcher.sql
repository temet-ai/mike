-- #696: opened_by = 'operator' means a person typed the prompt; a turn a program's prompt opened
-- says 'launcher'. Validated in 20261231212004.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.operator_turns DROP CONSTRAINT IF EXISTS operator_turns_opened_by_check;
ALTER TABLE memory.operator_turns ADD CONSTRAINT operator_turns_opened_by_check
    CHECK (opened_by IN ('operator', 'launcher', 'machine', 'agent')) NOT VALID;

COMMENT ON COLUMN memory.operator_turns.opened_by IS
    'operator = a person typed the prompt that opened the turn. launcher = a program wrote it: a '
    'print run''s prompt, the brief a session was launched with, or a line TemeT or temet-work '
    'typed. machine = a segment opened by an in-lane machine event (loop wakeup, peer message, '
    'hook feedback, background event, compaction, tool-loaded, channel wake, envelope). agent = a '
    'historical row opened before JC01 by a request carrying an agent id. NULL for rows written '
    'before JC01 until mike dossier-backfill fills them.';
