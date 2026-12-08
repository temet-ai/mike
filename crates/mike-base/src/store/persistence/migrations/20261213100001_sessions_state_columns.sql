-- #626 change A: the session row holds the session's state. Nullable columns with no default, so
-- adding them rewrites nothing; the catalogue change still takes ACCESS EXCLUSIVE, hence the lock
-- timeout. The constraints go on NOT VALID and are validated in the next migration, which does not
-- block writers.
--
-- kind is what the session is, kind_rule the evidence that decided it (ranked by
-- sessions.kind_rule_rank). client, client_version, permission_mode, model and context_window are
-- the client facts, request_facts_at the capture time of the main-lane request they came from.
-- last_heartbeat_at, ended_at and ended_reason feed sessions.lifecycle.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions
    ADD COLUMN IF NOT EXISTS kind              text,
    ADD COLUMN IF NOT EXISTS kind_rule         text,
    ADD COLUMN IF NOT EXISTS seat_role         text,
    ADD COLUMN IF NOT EXISTS client            text,
    ADD COLUMN IF NOT EXISTS client_version    text,
    ADD COLUMN IF NOT EXISTS permission_mode   text,
    ADD COLUMN IF NOT EXISTS model             text,
    ADD COLUMN IF NOT EXISTS context_window    integer,
    ADD COLUMN IF NOT EXISTS request_facts_at  timestamptz,
    ADD COLUMN IF NOT EXISTS parent_session_id bigint,
    ADD COLUMN IF NOT EXISTS last_heartbeat_at timestamptz,
    ADD COLUMN IF NOT EXISTS ended_at          timestamptz,
    ADD COLUMN IF NOT EXISTS ended_reason      text;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_kind_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_kind_check CHECK (kind IN (
    'interactive', 'print', 'ask_kit', 'fleet_seat', 'template', 'workflow', 'subagent',
    'wright_engineer', 'codex', 'agy', 'unknown')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_kind_rule_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_kind_rule_check CHECK (kind_rule IN (
    'launch_seat', 'wright', 'codex', 'ask_kit_cwd', 'entrypoint_sdk', 'path', 'probe',
    'jev_probe', 'probe_rejected', 'lane', 'legacy_class', 'launch_plain', 'entrypoint_cli',
    'flow', 'none')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_seat_role_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_seat_role_check
    CHECK (seat_role IN ('plain', 'template', 'fork')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_ended_reason_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_ended_reason_check CHECK (ended_reason IN (
    'released', 'reaped_dead_pid', 'lease_lapsed', 'lapsed', 'killed', 'launch_closed',
    'budget_released', 'runtime_ended')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_parent_session_id_fkey;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_parent_session_id_fkey
    FOREIGN KEY (parent_session_id) REFERENCES sessions.sessions (id) ON DELETE SET NULL NOT VALID;

-- Every row has a NULL parent here, so the index is empty and builds at once.
CREATE INDEX IF NOT EXISTS sessions_parent_session_idx
    ON sessions.sessions (parent_session_id) WHERE parent_session_id IS NOT NULL;
