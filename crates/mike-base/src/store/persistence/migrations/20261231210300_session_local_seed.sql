-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_sessions_machine_recent
    ON sessions.sessions (machine_uuid, last_seen DESC, id);
