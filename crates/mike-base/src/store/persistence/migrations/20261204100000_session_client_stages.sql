-- Which of mike's injection stages a session's client (tether) serves itself.
-- tether declares them when the session starts and on every /context call;
-- the routes it calls for a stage declare that stage. The proxy reads the set
-- and leaves those stages to the client from the session's first request, so
-- a session never gets the same block from both senders. Startup reloads the
-- recent rows, so a mike restart does not send the proxy's copies again.

CREATE TABLE IF NOT EXISTS sessions.client_stages (
    session_uuid uuid        PRIMARY KEY,
    stages       text[]      NOT NULL,
    declared_at  timestamptz NOT NULL DEFAULT now(),
    updated_at   timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_client_stages_updated_at ON sessions.client_stages (updated_at DESC);

COMMENT ON TABLE sessions.client_stages IS 'Injection stages a session''s client serves itself, as the client declared them (tether at session start and on /context; a stage''s own route when called). The proxy stands aside for these stages from the first request; startup reloads the last 7 days.';
