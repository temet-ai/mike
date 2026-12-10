-- #721: no code reads or writes the old class columns since #626's second change; the session's kind
-- on sessions.sessions decides the class. Their CHECK constraint goes with them.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts
    DROP COLUMN IF EXISTS session_class,
    DROP COLUMN IF EXISTS session_class_rule;
