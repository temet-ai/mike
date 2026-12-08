-- #626 change A: the hourly sweep's candidates, sessions with no kind yet or only rule 'none'.
-- Built in the migration on about 15,000 rows, well under the lock timeout; once kinds are filled
-- the index holds only the few sessions still waiting.
SET LOCAL lock_timeout = '2s';

CREATE INDEX IF NOT EXISTS sessions_kind_pending_idx
    ON sessions.sessions (id) WHERE kind IS NULL OR kind_rule = 'none';
