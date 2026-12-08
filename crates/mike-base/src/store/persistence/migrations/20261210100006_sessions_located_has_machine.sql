-- #630: a located session has a machine.
SET LOCAL lock_timeout = '5s';
ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_located_has_machine;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_located_has_machine
    CHECK (location_uuid IS NULL OR machine_uuid IS NOT NULL) NOT VALID;
