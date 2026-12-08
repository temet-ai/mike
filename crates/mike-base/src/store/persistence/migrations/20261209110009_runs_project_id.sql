-- Project state (#627): a run carries its project and its checkout, as fleets do.
ALTER TABLE launch.runs
    ADD COLUMN IF NOT EXISTS project_id bigint REFERENCES projects.projects(id),
    ADD COLUMN IF NOT EXISTS location_uuid uuid REFERENCES projects.locations(location_uuid) ON DELETE SET NULL;
CREATE INDEX IF NOT EXISTS runs_project_id ON launch.runs (project_id) WHERE project_id IS NOT NULL;

UPDATE launch.runs
   SET project_id = projects.resolve_scope_path(project_path),
       location_uuid = projects.resolve_scope_location(project_path)
 WHERE project_path IS NOT NULL AND project_id IS NULL;

DROP TRIGGER IF EXISTS trg_runs_reconcile_scope ON launch.runs;
CREATE TRIGGER trg_runs_reconcile_scope
    BEFORE INSERT OR UPDATE OF project_path ON launch.runs
    FOR EACH ROW EXECUTE FUNCTION projects.reconcile_scope_row('located');
