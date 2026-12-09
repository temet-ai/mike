-- #626 change B, migration g: the old class columns stop being required, so a change-B binary
-- can omit them while change-A binaries elsewhere still write both. A catalogue change only.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts
    ALTER COLUMN session_class DROP NOT NULL,
    ALTER COLUMN session_class_rule DROP NOT NULL;
