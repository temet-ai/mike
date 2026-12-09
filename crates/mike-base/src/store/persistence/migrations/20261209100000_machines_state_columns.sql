-- #628: projects.machines becomes the machine state. The name is set from the hostname once and
-- then only by the operator: an older build's upsert cannot write the hostname back over an
-- operator name, because the guard keeps it unless the transaction set mike.machine_rename.
-- version rises whenever a fact other than the sidecar's last-seen time changes, so readers can
-- tell a machine's state moved.
ALTER TABLE projects.machines
    ADD COLUMN IF NOT EXISTS name_source text NOT NULL DEFAULT 'host'
        CHECK (name_source IN ('host', 'operator')),
    ADD COLUMN IF NOT EXISTS host_name text,
    ADD COLUMN IF NOT EXISTS sidecar_version text,
    ADD COLUMN IF NOT EXISTS sidecar_seen_at timestamptz,
    ADD COLUMN IF NOT EXISTS version bigint NOT NULL DEFAULT 0;

UPDATE projects.machines SET host_name = name WHERE host_name IS NULL;

CREATE UNIQUE INDEX IF NOT EXISTS uq_projects_machines_lower_name
    ON projects.machines (lower(name));

CREATE OR REPLACE FUNCTION projects.machines_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.name_source = 'operator'
       AND current_setting('mike.machine_rename', true) IS DISTINCT FROM 'on' THEN
        NEW.name := OLD.name;
        NEW.name_source := OLD.name_source;
    END IF;
    IF NEW.version = OLD.version
       AND (NEW.name, NEW.name_source, NEW.host_name, NEW.sidecar_version)
           IS DISTINCT FROM (OLD.name, OLD.name_source, OLD.host_name, OLD.sidecar_version) THEN
        NEW.version := OLD.version + 1;
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS machines_guard ON projects.machines;
CREATE TRIGGER machines_guard
    BEFORE UPDATE ON projects.machines
    FOR EACH ROW EXECUTE FUNCTION projects.machines_guard();
