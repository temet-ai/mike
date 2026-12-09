-- #626 change B: the old class columns stop being required, so a change-B binary omits them while
-- change-A binaries on other machines still write both. The session's kind
-- (sessions.sessions.kind, read through sessions.session_class_of) replaces them; change C (#721)
-- drops them. A catalogue change only.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts
    ALTER COLUMN session_class DROP NOT NULL,
    ALTER COLUMN session_class_rule DROP NOT NULL;
