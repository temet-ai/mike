-- #630: a located session's machine is its location's. A location that moves to another machine
-- (machine_merge) carries its sessions' machine with it.
SET LOCAL lock_timeout = '5s';
ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_location_machine_fkey;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_location_machine_fkey
    FOREIGN KEY (location_uuid, machine_uuid)
    REFERENCES projects.locations (location_uuid, machine_uuid)
    ON UPDATE CASCADE ON DELETE NO ACTION
    DEFERRABLE INITIALLY DEFERRED NOT VALID;
