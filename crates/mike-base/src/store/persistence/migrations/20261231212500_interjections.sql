-- #697: what the operator typed into a session a program started (TemeT, temet-work, a fleet, ...).
-- One row per prompt. text is the whole message. kind and probability are null until the correction
-- classifier has answered; classified_at says when it did. The launcher and what the session was for
-- are read from sessions.sessions, and the turn from memory.operator_turns.start_request_id.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS memory.interjections (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id    bigint NOT NULL REFERENCES sessions.sessions(id) ON DELETE CASCADE,
    request_id    bigint NOT NULL REFERENCES requests.requests(id) ON DELETE CASCADE,
    text          text NOT NULL,
    kind          text,
    probability   real,
    created_at    timestamptz NOT NULL DEFAULT now(),
    classified_at timestamptz,
    CONSTRAINT interjections_request_id_key UNIQUE (request_id),
    CONSTRAINT interjections_kind_check CHECK (kind IN (
        'progress', 'push_to_finish', 'stage_correction', 'frustration', 'instruction',
        'clarification')),
    CONSTRAINT interjections_probability_check CHECK (probability BETWEEN 0 AND 1),
    CONSTRAINT interjections_classified_check
        CHECK (num_nonnulls(kind, probability, classified_at) IN (0, 3))
);

CREATE INDEX IF NOT EXISTS idx_interjections_created_at ON memory.interjections (created_at);
CREATE INDEX IF NOT EXISTS idx_interjections_session_id ON memory.interjections (session_id);
