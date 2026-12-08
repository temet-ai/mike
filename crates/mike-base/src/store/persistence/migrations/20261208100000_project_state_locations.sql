-- Project state (#627): the prefix index the one lookup uses, and the re-placement stamp.
-- A location with replacement_done_at NULL still owes its machine a re-placement of the
-- sessions under its root. Existing locations are stamped: their backlog is moved by
-- `mike resolve-session-projects --rule replace` on each machine, not at boot.
CREATE INDEX IF NOT EXISTS locations_machine_root_prefix
    ON projects.locations (machine_uuid, root_path text_pattern_ops);

ALTER TABLE projects.locations ADD COLUMN IF NOT EXISTS replacement_done_at timestamptz;
UPDATE projects.locations SET replacement_done_at = now() WHERE replacement_done_at IS NULL;

-- A move, a machine merge, a change of project or a checkout coming back re-arms it.
CREATE OR REPLACE FUNCTION projects.rearm_location_replacement() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.root_path IS DISTINCT FROM OLD.root_path
       OR NEW.machine_uuid IS DISTINCT FROM OLD.machine_uuid
       OR NEW.project_id IS DISTINCT FROM OLD.project_id
       OR (OLD.gone_at IS NOT NULL AND NEW.gone_at IS NULL) THEN
        NEW.replacement_done_at := NULL;
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_locations_rearm_replacement ON projects.locations;
CREATE TRIGGER trg_locations_rearm_replacement
    BEFORE UPDATE OF root_path, machine_uuid, project_id, gone_at ON projects.locations
    FOR EACH ROW EXECUTE FUNCTION projects.rearm_location_replacement();
