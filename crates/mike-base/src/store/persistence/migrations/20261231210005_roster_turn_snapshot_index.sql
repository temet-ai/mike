-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_operator_turns_session_closed
    ON memory.operator_turns (session_id, closed_at DESC, id DESC)
    WHERE closed_at IS NOT NULL;
