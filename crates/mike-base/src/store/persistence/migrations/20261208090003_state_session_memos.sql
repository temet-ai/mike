-- #632: what mike gave, held back or decided for a session, per session, kind and subkey. No foreign
-- key: a memo can be written before the session row exists, and the retention worker deletes the memos
-- of swept sessions. client_take is #631's kind; it is in this first CHECK so #631 changes no
-- constraint on a live table.
CREATE TABLE IF NOT EXISTS state.session_memos (
    session_uuid uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'lesson_score', 'steer_debounce', 'verdict_deferred', 'roster_delivered', 'notices_seen',
        'agent_lessons_client', 'agent_lessons_proxy', 'wake', 'filter_replay', 'client_take'
    )),
    subkey text NOT NULL,
    value jsonb NOT NULL,
    expires_at timestamptz,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (session_uuid, kind, subkey)
);

CREATE INDEX IF NOT EXISTS idx_state_session_memos_kind_updated
    ON state.session_memos (kind, updated_at);
CREATE INDEX IF NOT EXISTS idx_state_session_memos_expires
    ON state.session_memos (expires_at) WHERE expires_at IS NOT NULL;
