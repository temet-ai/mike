-- #629: a running mike's live facts on its own boot row: the roles and workers this build knows,
-- the settings generation it has loaded and the restart-only keys waiting for a restart, its
-- database listener and its change feed. A boot with known_roles NULL comes from an older build.
SET LOCAL lock_timeout = '5s';

ALTER TABLE state.boots
    ADD COLUMN IF NOT EXISTS known_roles text[],
    ADD COLUMN IF NOT EXISTS expected_workers text[],
    ADD COLUMN IF NOT EXISTS settings_version bigint,
    ADD COLUMN IF NOT EXISTS settings_loaded_at timestamptz,
    ADD COLUMN IF NOT EXISTS restart_pending text[],
    ADD COLUMN IF NOT EXISTS listener text
        CHECK (listener IN ('connecting', 'connected', 'backing_off')),
    ADD COLUMN IF NOT EXISTS listener_since timestamptz,
    ADD COLUMN IF NOT EXISTS last_notice_at timestamptz,
    ADD COLUMN IF NOT EXISTS feed text CHECK (feed IN ('alive', 'stopped')),
    ADD COLUMN IF NOT EXISTS feed_since timestamptz;
