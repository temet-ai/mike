-- no-transaction
-- #634: the session view counts a session's calls in the last 24 h on every load, and the
-- session-actors figure groups calls by session; both read llm.calls by session and time.
CREATE INDEX CONCURRENTLY IF NOT EXISTS llm_calls_session_created_idx
    ON llm.calls (session_id, created_at) WHERE session_id IS NOT NULL;
