-- #630: a located session's project is its location's. No cascade: a writer that changes a
-- location's project moves its sessions, and their copies, in the same transaction
-- (project_merge, project_state::place::move_session).
SET LOCAL lock_timeout = '5s';
ALTER TABLE sessions.sessions DROP CONSTRAINT IF EXISTS sessions_location_project_fkey;
ALTER TABLE sessions.sessions ADD CONSTRAINT sessions_location_project_fkey
    FOREIGN KEY (location_uuid, project_id)
    REFERENCES projects.locations (location_uuid, project_id)
    ON UPDATE NO ACTION ON DELETE NO ACTION
    DEFERRABLE INITIALLY DEFERRED NOT VALID;
