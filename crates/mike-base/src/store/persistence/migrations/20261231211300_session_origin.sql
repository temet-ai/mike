-- #695: what started a session and what for, beside its kind. launcher is who started it,
-- launcher_rule the evidence that decided it (ranked by sessions.launcher_rule_rank), launched_for
-- the issue, step, stage and role, the fleet run and seat, the asking session, or the mike job.
-- Nullable columns with no default, so adding them rewrites nothing. The constraints go on NOT VALID
-- and the next migration validates them without blocking writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions
    ADD COLUMN IF NOT EXISTS launcher      text,
    ADD COLUMN IF NOT EXISTS launcher_rule text,
    ADD COLUMN IF NOT EXISTS launched_for  jsonb;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_launcher_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_launcher_check CHECK (launcher IN (
    'person', 'mike_spawn', 'mike_fleet', 'temet_herdr', 'temet_work', 'ask_kit', 'mike_job',
    'other_program')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_launcher_rule_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_launcher_rule_check CHECK (launcher_rule IN (
    'header', 'launch', 'wright', 'ask_kit_cwd', 'temet_cwd', 'prompt', 'entrypoint_sdk',
    'entrypoint_cli', 'none')) NOT VALID;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_launched_for_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_launched_for_check
    CHECK (jsonb_typeof(launched_for) = 'object') NOT VALID;

-- Mirrored in Rust by session_state::origin::OriginRule::rank and ::supersedes, with a parity test.
CREATE OR REPLACE FUNCTION sessions.launcher_rule_rank(p_rule text)
RETURNS integer
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT CASE p_rule
    WHEN 'header'         THEN 9
    WHEN 'launch'         THEN 8
    WHEN 'wright'         THEN 7
    WHEN 'ask_kit_cwd'    THEN 6
    WHEN 'temet_cwd'      THEN 5
    WHEN 'prompt'         THEN 4
    WHEN 'entrypoint_sdk' THEN 3
    WHEN 'entrypoint_cli' THEN 2
    WHEN 'none'           THEN 1
END
$$;

CREATE OR REPLACE FUNCTION sessions.launcher_rule_supersedes(p_new text, p_old text)
RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT p_old IS NULL
    OR sessions.launcher_rule_rank(p_new) > sessions.launcher_rule_rank(p_old)
$$;

-- The hourly sweep walks the sessions that have no launcher yet, newest first.
CREATE INDEX IF NOT EXISTS sessions_launcher_pending_idx
    ON sessions.sessions (id) WHERE launcher IS NULL;
