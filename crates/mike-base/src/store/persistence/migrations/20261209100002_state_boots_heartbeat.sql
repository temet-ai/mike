-- #628: the one heartbeat. The running process updates its own boot row every 60 s; a machine is
-- up while its newest boot's heartbeat is under 180 s old. A boot from an older build has none.
ALTER TABLE state.boots ADD COLUMN IF NOT EXISTS heartbeat_at timestamptz;
