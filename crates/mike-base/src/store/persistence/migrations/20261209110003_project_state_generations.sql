-- Project state (#627): three in-memory indexes follow committed changes from any process
-- through memory.change_generations, which already notifies proxy.row_changed.
--   project_locations: LocationIndex reloads this machine's locations;
--   recall_topics:     RecallTopics reloads the live topic rows (the table comes later);
--   filter_rules:      FilterService rebuilds its rule set.
INSERT INTO memory.change_generations (name)
VALUES ('project_locations'), ('recall_topics'), ('filter_rules')
ON CONFLICT (name) DO NOTHING;

DROP TRIGGER IF EXISTS trg_locations_generation_ins ON projects.locations;
CREATE TRIGGER trg_locations_generation_ins
    AFTER INSERT ON projects.locations REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('project_locations');

DROP TRIGGER IF EXISTS trg_locations_generation_del ON projects.locations;
CREATE TRIGGER trg_locations_generation_del
    AFTER DELETE ON projects.locations REFERENCING OLD TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('project_locations');

DROP TRIGGER IF EXISTS trg_locations_generation_upd ON projects.locations;
CREATE TRIGGER trg_locations_generation_upd
    AFTER UPDATE OF root_path, project_id, machine_uuid, gone_at ON projects.locations
    FOR EACH ROW
    WHEN (OLD.root_path IS DISTINCT FROM NEW.root_path
          OR OLD.project_id IS DISTINCT FROM NEW.project_id
          OR OLD.machine_uuid IS DISTINCT FROM NEW.machine_uuid
          OR (OLD.gone_at IS NULL) IS DISTINCT FROM (NEW.gone_at IS NULL))
    EXECUTE FUNCTION memory.bump_change_generation('project_locations');

-- A location's container status depends on the project of the locations below it, and a
-- machine: home matches differently, so a project's path change also moves the index.
DROP TRIGGER IF EXISTS trg_projects_locations_generation_upd ON projects.projects;
CREATE TRIGGER trg_projects_locations_generation_upd
    AFTER UPDATE OF merged_into_id ON projects.projects
    FOR EACH ROW
    WHEN (OLD.merged_into_id IS DISTINCT FROM NEW.merged_into_id)
    EXECUTE FUNCTION memory.bump_change_generation('project_locations');

DROP TRIGGER IF EXISTS trg_rules_generation_ins ON rules.rules;
CREATE TRIGGER trg_rules_generation_ins
    AFTER INSERT ON rules.rules REFERENCING NEW TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('filter_rules');

DROP TRIGGER IF EXISTS trg_rules_generation_del ON rules.rules;
CREATE TRIGGER trg_rules_generation_del
    AFTER DELETE ON rules.rules REFERENCING OLD TABLE AS changed_rows
    FOR EACH STATEMENT EXECUTE FUNCTION memory.bump_change_generation_if_rows('filter_rules');

DROP TRIGGER IF EXISTS trg_rules_generation_upd ON rules.rules;
CREATE TRIGGER trg_rules_generation_upd
    AFTER UPDATE ON rules.rules
    FOR EACH ROW WHEN (OLD.* IS DISTINCT FROM NEW.*)
    EXECUTE FUNCTION memory.bump_change_generation('filter_rules');
