-- #721: the session's Claude Code version lives on sessions.sessions.client_version; nothing writes or
-- reads the channel's copy since #626's second change.
SET LOCAL lock_timeout = '2s';

ALTER TABLE remote_control.channels DROP COLUMN IF EXISTS client_version;
