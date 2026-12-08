-- #630: a session's machine is a machine mike knows. Deferred, because a binary older than #630
-- deletes a merged legacy machine before it retags that machine's sessions.
SET LOCAL lock_timeout = '5s';
ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_machine_fkey;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_machine_fkey
    FOREIGN KEY (machine_uuid) REFERENCES projects.machines (machine_uuid)
    DEFERRABLE INITIALLY DEFERRED NOT VALID;
