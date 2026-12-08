-- Project state (#627): a fleet carries its project and its checkout. A fleet with only a
-- path belongs to no project. projects.reconcile_scope_row reconciles old writers.
ALTER TABLE launch.fleets
    ADD COLUMN IF NOT EXISTS project_id bigint REFERENCES projects.projects(id),
    ADD COLUMN IF NOT EXISTS location_uuid uuid REFERENCES projects.locations(location_uuid) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS fleets_project_created ON launch.fleets (project_id, created_at DESC)
    WHERE project_id IS NOT NULL;

UPDATE launch.fleets
   SET project_id = projects.resolve_scope_path(project_path),
       location_uuid = projects.resolve_scope_location(project_path)
 WHERE project_id IS NULL;

DROP TRIGGER IF EXISTS trg_fleets_reconcile_scope ON launch.fleets;
CREATE TRIGGER trg_fleets_reconcile_scope
    BEFORE INSERT OR UPDATE OF project_path ON launch.fleets
    FOR EACH ROW EXECUTE FUNCTION projects.reconcile_scope_row('located');

-- A fleet's comms thread finds its project by the fleet's project_id first.
CREATE OR REPLACE FUNCTION mailbox.fleet_project_id(p_fleet_uuid uuid) RETURNS bigint
LANGUAGE sql STABLE AS $$
    SELECT COALESCE(
        (SELECT COALESCE(p.merged_into_id, p.id)
           FROM launch.fleets f
           JOIN projects.projects p ON p.id = f.project_id
          WHERE f.fleet_uuid = p_fleet_uuid),
        (SELECT COALESCE(p.merged_into_id, p.id)
           FROM launch.fleets f
           JOIN projects.projects p ON p.project_path = f.project_path
          WHERE f.fleet_uuid = p_fleet_uuid AND f.project_id IS NULL
          LIMIT 1),
        (SELECT s.project_id
           FROM launch.fleets f
           JOIN launch.launches l ON l.run_id = f.run_id
           JOIN sessions.sessions s ON s.session_uuid = l.session_uuid
          WHERE f.fleet_uuid = p_fleet_uuid AND s.project_id IS NOT NULL
          ORDER BY l.created_at
          LIMIT 1))
$$;
