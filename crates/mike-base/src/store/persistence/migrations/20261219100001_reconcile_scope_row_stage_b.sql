-- Project state, stage B (#663): projects.reconcile_scope_row for writers that no longer name
-- project_path. In order, for rules.rules (TG_ARGV[0] = 'rule') and launch.fleets and
-- launch.runs (TG_ARGV[0] = 'located'):
--   - `SET LOCAL mike.scope_writer = 'migration'` leaves the row alone (the final
--     reconciliations below set ids and paths themselves);
--   - an INSERT with no path and a project id gets project_path filled with the row's
--     display path (its location's root, else its project's key), so the NOT NULL
--     launch.fleets.project_path holds and stage A readers get a value; an UPDATE that
--     changes the id or location and not the path refreshes it the same way. Neither ever
--     changes the project_id or location_uuid the writer set. A rule made global (its
--     project_id set to NULL) loses its path too, so stage A does not read it as unresolved;
--   - a project-state writer (`mike.scope_writer = 'project_state'`) is left alone, as in
--     stage A;
--   - any other INSERT with a path, or change of path, comes from an older binary: the ids
--     are re-resolved from the path as in stage A. A rule whose path names no project is
--     copied into projects.retired_scoped_rows and soft-deleted, so a stage B reader, for
--     which a NULL project_id means global, never takes it for a global rule.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION projects.reconcile_scope_row() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    writer text := current_setting('mike.scope_writer', true);
    located boolean := TG_NARGS > 0 AND TG_ARGV[0] = 'located';
    rule boolean := TG_NARGS > 0 AND TG_ARGV[0] = 'rule';
    location uuid;
    moved boolean;
BEGIN
    IF writer IS NOT DISTINCT FROM 'migration' THEN
        RETURN NEW;
    END IF;
    IF located THEN
        location := NEW.location_uuid;
    END IF;
    IF TG_OP = 'INSERT' AND NEW.project_path IS NULL THEN
        IF NEW.project_id IS NOT NULL THEN
            NEW.project_path := projects.scope_display_path(NEW.project_id, location);
        END IF;
        RETURN NEW;
    END IF;
    IF TG_OP = 'UPDATE' AND NEW.project_path IS NOT DISTINCT FROM OLD.project_path THEN
        moved := NEW.project_id IS DISTINCT FROM OLD.project_id;
        IF located THEN
            moved := moved OR location IS DISTINCT FROM OLD.location_uuid;
        END IF;
        IF NEW.project_id IS NOT NULL AND moved THEN
            NEW.project_path := COALESCE(projects.scope_display_path(NEW.project_id, location),
                                         NEW.project_path);
        ELSIF rule AND NEW.project_id IS NULL AND OLD.project_id IS NOT NULL THEN
            NEW.project_path := NULL;
        END IF;
        RETURN NEW;
    END IF;
    IF writer IS NOT DISTINCT FROM 'project_state' THEN
        RETURN NEW;
    END IF;
    NEW.project_id := projects.resolve_scope_path(NEW.project_path);
    IF located THEN
        NEW.location_uuid := projects.resolve_scope_location(NEW.project_path);
    END IF;
    IF rule AND NEW.project_id IS NULL AND NEW.project_path IS NOT NULL THEN
        PERFORM projects.retire_scoped_row('rules.rules', NEW.uuid::text, to_jsonb(NEW),
                                           NEW.project_path);
        NEW.deleted_at := COALESCE(NEW.deleted_at, now());
        NEW.enabled := false;
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_rules_reconcile_scope ON rules.rules;
CREATE TRIGGER trg_rules_reconcile_scope
    BEFORE INSERT OR UPDATE OF project_path, project_id ON rules.rules
    FOR EACH ROW EXECUTE FUNCTION projects.reconcile_scope_row('rule');
