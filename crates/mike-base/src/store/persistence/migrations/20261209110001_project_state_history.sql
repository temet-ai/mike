-- Project state (#627): the old roots and names a project was known by, so an old path
-- or name still resolves after a move or a rename. Triggers write them, so a plain
-- UPDATE from any binary, old or new, keeps the old value.
-- A former root carries no machine: lookups join the location's current machine, so a
-- machine merge keeps it resolvable on the surviving machine.
CREATE TABLE IF NOT EXISTS projects.location_former_roots (
    location_uuid uuid NOT NULL REFERENCES projects.locations(location_uuid) ON DELETE CASCADE,
    root_path     text NOT NULL CHECK (btrim(root_path) <> ''),
    moved_at      timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (location_uuid, root_path)
);
CREATE INDEX IF NOT EXISTS location_former_roots_root ON projects.location_former_roots (root_path);

CREATE TABLE IF NOT EXISTS projects.project_former_names (
    project_id  bigint NOT NULL REFERENCES projects.projects(id) ON DELETE CASCADE,
    name        text NOT NULL CHECK (btrim(name) <> ''),
    replaced_at timestamptz NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS project_former_names_key
    ON projects.project_former_names (project_id, lower(name));
CREATE INDEX IF NOT EXISTS project_former_names_name ON projects.project_former_names (lower(name));

CREATE OR REPLACE FUNCTION projects.record_former_root() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF rtrim(OLD.root_path, '/') IS DISTINCT FROM rtrim(NEW.root_path, '/') THEN
        INSERT INTO projects.location_former_roots (location_uuid, root_path)
        VALUES (NEW.location_uuid, rtrim(OLD.root_path, '/'))
        ON CONFLICT (location_uuid, root_path) DO UPDATE SET moved_at = now();
        DELETE FROM projects.location_former_roots
         WHERE location_uuid = NEW.location_uuid AND root_path = rtrim(NEW.root_path, '/');
    END IF;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS trg_locations_former_root ON projects.locations;
CREATE TRIGGER trg_locations_former_root
    AFTER UPDATE OF root_path ON projects.locations
    FOR EACH ROW EXECUTE FUNCTION projects.record_former_root();

CREATE OR REPLACE FUNCTION projects.record_former_name() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    old_name text := COALESCE(OLD.custom_name, OLD.display_name);
    new_name text := COALESCE(NEW.custom_name, NEW.display_name);
BEGIN
    IF lower(btrim(old_name)) IS DISTINCT FROM lower(btrim(new_name)) AND btrim(old_name) <> '' THEN
        INSERT INTO projects.project_former_names (project_id, name)
        VALUES (NEW.id, old_name)
        ON CONFLICT (project_id, lower(name)) DO UPDATE SET replaced_at = now();
        DELETE FROM projects.project_former_names
         WHERE project_id = NEW.id AND lower(name) = lower(new_name);
    END IF;
    RETURN NULL;
END;
$$;

DROP TRIGGER IF EXISTS trg_projects_former_name ON projects.projects;
CREATE TRIGGER trg_projects_former_name
    AFTER UPDATE OF custom_name ON projects.projects
    FOR EACH ROW EXECUTE FUNCTION projects.record_former_name();
