-- Project state (#627): filter rules are scoped by project id. The path column stays for
-- binaries that still write it; this trigger reconciles their writes.
--
-- projects.reconcile_scope_row runs before an INSERT or a change of project_path on
-- rules.rules, launch.fleets and launch.runs. A writer of the project state runs
-- `SET LOCAL mike.scope_writer = 'project_state'` in its transaction and sets project_id
-- (and location_uuid) itself, so the trigger leaves its row alone. For any other writer:
--   - an INSERT with no path keeps whatever project_id and location_uuid it supplied;
--   - an INSERT with a path, or a change of path, re-resolves project_id from the path
--     (NULL when machines disagree or nothing matches: such a row is "unresolved scope",
--     never global), and for fleets and runs (TG_ARGV[0] = 'located') location_uuid from
--     the one live location whose root is exactly the path.
CREATE OR REPLACE FUNCTION projects.reconcile_scope_row() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF current_setting('mike.scope_writer', true) IS NOT DISTINCT FROM 'project_state' THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'INSERT' AND NEW.project_path IS NULL THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'UPDATE' AND NEW.project_path IS NOT DISTINCT FROM OLD.project_path THEN
        RETURN NEW;
    END IF;
    NEW.project_id := projects.resolve_scope_path(NEW.project_path);
    IF TG_NARGS > 0 AND TG_ARGV[0] = 'located' THEN
        NEW.location_uuid := projects.resolve_scope_location(NEW.project_path);
    END IF;
    RETURN NEW;
END;
$$;

ALTER TABLE rules.rules ADD COLUMN IF NOT EXISTS project_id bigint REFERENCES projects.projects(id);
CREATE INDEX IF NOT EXISTS rules_project_id ON rules.rules (project_id) WHERE project_id IS NOT NULL;

UPDATE rules.rules SET project_id = projects.resolve_scope_path(project_path)
 WHERE project_path IS NOT NULL AND project_id IS NULL;

DROP TRIGGER IF EXISTS trg_rules_reconcile_scope ON rules.rules;
CREATE TRIGGER trg_rules_reconcile_scope
    BEFORE INSERT OR UPDATE OF project_path ON rules.rules
    FOR EACH ROW EXECUTE FUNCTION projects.reconcile_scope_row();
