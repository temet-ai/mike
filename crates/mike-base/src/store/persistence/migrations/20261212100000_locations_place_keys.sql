-- #630: the targets of the session place keys. A located session's project and machine are its
-- location's, so sessions reference (location_uuid, project_id) and (location_uuid, machine_uuid).
SET LOCAL lock_timeout = '5s';
CREATE UNIQUE INDEX IF NOT EXISTS locations_location_project_key
    ON projects.locations (location_uuid, project_id);
CREATE UNIQUE INDEX IF NOT EXISTS locations_location_machine_key
    ON projects.locations (location_uuid, machine_uuid);
