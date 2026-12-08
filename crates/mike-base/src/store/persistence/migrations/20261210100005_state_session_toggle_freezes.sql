-- #629: the feature toggles a session got at its first request, recorded once (the first insert
-- wins), so a restart or another machine keeps them. Neither uuid has a foreign key: the insert
-- runs before capture has written the session, and on a machine that may not have registered.
-- Rows older than 30 days are swept; each machine loads its own last 30 days at boot.
CREATE TABLE IF NOT EXISTS state.session_toggle_freezes (
    session_uuid uuid PRIMARY KEY,
    machine_uuid uuid NOT NULL,
    boot_id bigint,
    version bigint,
    toggles jsonb NOT NULL,
    frozen_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_session_toggle_freezes_machine_frozen
    ON state.session_toggle_freezes (machine_uuid, frozen_at);
