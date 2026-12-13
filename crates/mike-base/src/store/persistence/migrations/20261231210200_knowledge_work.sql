SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.knowledge_sources
    ADD COLUMN collector text NOT NULL DEFAULT 'external'
    CHECK (collector IN ('external','builtin','declaration'));

UPDATE memory.knowledge_sources
SET collector = CASE
    WHEN location_uuid IS NULL OR name IN ('claude-memory','skills','instructions') THEN 'builtin'
    ELSE 'declaration' END
WHERE scan_fingerprint IS NOT NULL AND scan_fingerprint_generation = generation;

CREATE TABLE state.knowledge_work (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    machine_uuid uuid NOT NULL REFERENCES projects.machines(machine_uuid) ON DELETE CASCADE,
    location_uuid uuid REFERENCES projects.locations(location_uuid) ON DELETE CASCADE,
    source_uuid uuid REFERENCES memory.knowledge_sources(source_uuid) ON DELETE CASCADE,
    purpose text NOT NULL CHECK (purpose IN ('catalog','checkout','collect')),
    checkout_cache jsonb NOT NULL DEFAULT '{}',
    specification jsonb,
    spec_version bigint NOT NULL DEFAULT 1,
    retired boolean NOT NULL DEFAULT false,
    pending bigint NOT NULL DEFAULT 1,
    processed bigint NOT NULL DEFAULT 0 CHECK (processed <= pending),
    reason text NOT NULL DEFAULT 'discovery',
    dirty text[] NOT NULL DEFAULT '{}',
    due_at timestamptz NOT NULL DEFAULT now(),
    reconcile_at timestamptz NOT NULL DEFAULT now(),
    audit_at timestamptz NOT NULL DEFAULT now() + interval '6 hours',
    boot_id bigint REFERENCES state.boots(id) ON DELETE SET NULL,
    fence bigint NOT NULL DEFAULT 0,
    expires_at timestamptz,
    attempts int NOT NULL DEFAULT 0,
    last_error text,
    verified_at timestamptz,
    indexed_generation bigint,
    body_bytes bigint NOT NULL DEFAULT 0,
    unchanged_bytes bigint NOT NULL DEFAULT 0,
    files_checked bigint NOT NULL DEFAULT 0,
    updates bigint NOT NULL DEFAULT 0,
    UNIQUE NULLS NOT DISTINCT (machine_uuid, location_uuid, source_uuid, purpose),
    CHECK ((purpose = 'collect') = (source_uuid IS NOT NULL)),
    CHECK ((purpose = 'collect') = (specification IS NOT NULL)),
    CHECK (purpose <> 'checkout' OR location_uuid IS NOT NULL)
);
CREATE UNIQUE INDEX knowledge_work_source ON state.knowledge_work(source_uuid);
CREATE INDEX knowledge_work_due ON state.knowledge_work(machine_uuid, due_at, id) WHERE NOT retired;
CREATE INDEX knowledge_work_restart ON state.knowledge_work
    (machine_uuid, coalesce(verified_at, '-infinity'::timestamptz), id)
    WHERE NOT retired AND expires_at IS NULL AND pending = processed;
CREATE INDEX knowledge_work_location ON state.knowledge_work(location_uuid);
CREATE INDEX knowledge_work_boot ON state.knowledge_work(boot_id) WHERE boot_id IS NOT NULL;

CREATE TABLE memory.knowledge_file_state (
    source_uuid uuid PRIMARY KEY REFERENCES memory.knowledge_sources(source_uuid) ON DELETE CASCADE,
    files jsonb NOT NULL,
    CHECK (jsonb_typeof(files) = 'object')
);

CREATE FUNCTION state.knowledge_location_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        UPDATE state.knowledge_work SET machine_uuid = NEW.machine_uuid,
            pending = pending + 1, due_at = now(), reason = 'location',
            spec_version = spec_version + 1, fence = fence + 1, expires_at = NULL,
            indexed_generation = NULL, attempts = 0
          WHERE location_uuid = NEW.location_uuid;
    ELSE
        INSERT INTO state.knowledge_work(machine_uuid, location_uuid, purpose)
        VALUES (NEW.machine_uuid, NEW.location_uuid, 'catalog'),
               (NEW.machine_uuid, NEW.location_uuid, 'checkout');
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER knowledge_location_insert AFTER INSERT ON projects.locations
FOR EACH ROW EXECUTE FUNCTION state.knowledge_location_changed();
CREATE TRIGGER knowledge_location_update AFTER UPDATE OF machine_uuid, root_path, project_id, gone_at
ON projects.locations FOR EACH ROW
WHEN ((OLD.machine_uuid, OLD.root_path, OLD.project_id, OLD.gone_at)
      IS DISTINCT FROM (NEW.machine_uuid, NEW.root_path, NEW.project_id, NEW.gone_at))
EXECUTE FUNCTION state.knowledge_location_changed();

CREATE FUNCTION state.knowledge_source_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE owner_id uuid;
BEGIN
    owner_id := NEW.machine_uuid;
    IF NEW.location_uuid IS NOT NULL THEN
        SELECT machine_uuid INTO owner_id FROM projects.locations WHERE location_uuid = NEW.location_uuid;
    END IF;
    IF owner_id IS NULL THEN
        DELETE FROM state.knowledge_work WHERE source_uuid = NEW.source_uuid;
    ELSE
        UPDATE state.knowledge_work SET machine_uuid = owner_id, location_uuid = NEW.location_uuid,
            pending = pending + 1, due_at = now(), reason = 'source',
            spec_version = spec_version + 1, fence = fence + 1, expires_at = NULL,
            indexed_generation = NULL, attempts = 0
          WHERE source_uuid = NEW.source_uuid;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER knowledge_source_update AFTER UPDATE OF machine_uuid, location_uuid, root_kind, rel_root, memory_base, root_path
ON memory.knowledge_sources FOR EACH ROW
WHEN ((OLD.machine_uuid, OLD.location_uuid, OLD.root_kind, OLD.rel_root, OLD.memory_base, OLD.root_path)
      IS DISTINCT FROM (NEW.machine_uuid, NEW.location_uuid, NEW.root_kind, NEW.rel_root, NEW.memory_base, NEW.root_path))
EXECUTE FUNCTION state.knowledge_source_changed();

INSERT INTO state.knowledge_work(machine_uuid, location_uuid, purpose)
SELECT l.machine_uuid, l.location_uuid, p.purpose
FROM projects.locations l CROSS JOIN (VALUES ('catalog'), ('checkout')) AS p(purpose);
