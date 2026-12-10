-- #631: how a session continues its parent, as its client reported it (resume, fork or clear).
-- Nullable with no default, so adding it rewrites nothing; the check goes on NOT VALID and is
-- validated in the next migration, which does not block writers.
SET LOCAL lock_timeout = '2s';

ALTER TABLE sessions.sessions ADD COLUMN IF NOT EXISTS parent_via text;

ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_parent_via_check;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_parent_via_check
    CHECK (parent_via IN ('resume', 'fork', 'clear')) NOT VALID;

COMMENT ON COLUMN sessions.sessions.parent_via IS
    'How the session continues parent_session_id, as its client (tether) reported it at start: resume, fork or clear. NULL when no client reported it.';
