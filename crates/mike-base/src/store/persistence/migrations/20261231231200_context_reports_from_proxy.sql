-- #1066: the proxy reports a new context for a Codex session when a prompt it gave lessons with is
-- gone from the history Codex sends, after a compaction or a step back.
SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_context_reports
    DROP CONSTRAINT IF EXISTS session_context_reports_reporter_check;
ALTER TABLE state.session_context_reports
    ADD CONSTRAINT session_context_reports_reporter_check CHECK (reporter IN ('tether', 'proxy'));
