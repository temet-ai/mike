SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE TRIGGER trg_sessions_project_change_generation_upd
    AFTER UPDATE OF project_id, location_uuid, project_resolution, machine_uuid ON sessions.sessions
    FOR EACH ROW
    WHEN ((OLD.project_id, OLD.location_uuid, OLD.project_resolution, OLD.machine_uuid)
          IS DISTINCT FROM (NEW.project_id, NEW.location_uuid, NEW.project_resolution, NEW.machine_uuid))
    EXECUTE FUNCTION memory.bump_change_generation('session_projects');

CREATE OR REPLACE TRIGGER trg_merged_session_generation
    AFTER UPDATE OF merged_into_id ON projects.projects
    FOR EACH ROW WHEN (OLD.merged_into_id IS DISTINCT FROM NEW.merged_into_id)
    EXECUTE FUNCTION memory.bump_change_generation('session_projects');

CREATE OR REPLACE TRIGGER trg_sessions_project_change_generation_del
    AFTER DELETE ON sessions.sessions
    FOR EACH ROW
    WHEN (OLD.location_uuid IS NOT NULL OR OLD.project_resolution <> 'unresolved')
    EXECUTE FUNCTION memory.bump_change_generation('session_projects');
