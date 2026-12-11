-- #604: a session whose cwd is a TemeT or temet-work stage folder is kind 'stage', decided by rule
-- 'stage_cwd'. The constraints go on NOT VALID and are validated in a later migration, which does
-- not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_kind_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_kind_check CHECK (kind IN (
    'interactive', 'print', 'ask_kit', 'fleet_seat', 'template', 'workflow', 'subagent',
    'wright_engineer', 'codex', 'agy', 'stage', 'unknown')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_kind_rule_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_kind_rule_check CHECK (kind_rule IN (
    'launch_seat', 'wright', 'codex', 'ask_kit_cwd', 'stage_cwd', 'entrypoint_sdk', 'path',
    'probe', 'jev_probe', 'probe_rejected', 'lane', 'legacy_class', 'launch_plain',
    'entrypoint_cli', 'flow', 'none')) NOT VALID;
