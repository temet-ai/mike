-- no-transaction
-- Commits are about 3% of change events. The change_author labeller looks up each candidate session's commits in a
-- six-hour window, and the verifier precheck reads a session's last commits; both went through the session_id index
-- and dropped every other event of the session.
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_change_events_commit_session_at
    ON workspace.change_events (session_id, at) WHERE kind = 'commit';
