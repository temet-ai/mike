-- #626 change A: a client's report that a session's context was compacted or cleared. event_id
-- is the client's id for the event, kept across retries, so a resent report is a conflict and a
-- no-op. at is the client's time of the event.
SET LOCAL lock_timeout = '2s';

CREATE SCHEMA IF NOT EXISTS state;

CREATE TABLE IF NOT EXISTS state.session_context_reports (
    id          bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id  bigint      NOT NULL REFERENCES sessions.sessions (id) ON DELETE CASCADE,
    event_id    uuid        NOT NULL,
    cause       text        NOT NULL CHECK (cause IN ('compacted', 'cleared')),
    at          timestamptz NOT NULL,
    reporter    text        NOT NULL CHECK (reporter IN ('tether')),
    received_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT session_context_reports_event_key UNIQUE (session_id, event_id)
);
