-- Project state, stage B (#663): checkout and claude_memory knowledge sources are written
-- with root_path NULL; their root is derived from the location (memory.knowledge_source_roots).
-- Until stage C (#664) NULLs the old rows and adds the CHECK, a BEFORE trigger fills a NULL
-- root_path of such a row with that derived directory, so binaries that still read
-- root_path get one. The classify trigger keeps the writer's kind when root_path is NULL.
-- Triggers fire in name order: classify, then fill.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.knowledge_sources ALTER COLUMN root_path DROP NOT NULL;

CREATE OR REPLACE FUNCTION memory.classify_knowledge_source_row() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    kind record;
BEGIN
    IF current_setting('mike.scope_writer', true) IS NOT DISTINCT FROM 'project_state' THEN
        RETURN NEW;
    END IF;
    IF NEW.root_path IS NULL THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'UPDATE'
       AND NEW.root_path IS NOT DISTINCT FROM OLD.root_path
       AND NEW.location_uuid IS NOT DISTINCT FROM OLD.location_uuid THEN
        RETURN NEW;
    END IF;
    SELECT * INTO kind FROM memory.classify_knowledge_root(NEW.location_uuid, NEW.root_path);
    NEW.root_kind := COALESCE(kind.root_kind, 'absolute');
    NEW.rel_root := kind.rel_root;
    NEW.memory_base := kind.memory_base;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION memory.derived_knowledge_root(
    kind text, location uuid, rel text, base text) RETURNS text
LANGUAGE sql STABLE AS $$
    SELECT CASE kind
             WHEN 'checkout' THEN
               CASE WHEN COALESCE(rel, '') = '' THEN rtrim(l.root_path, '/')
                    ELSE rtrim(l.root_path, '/') || '/' || rel END
             WHEN 'claude_memory' THEN
               base || '/' || projects.claude_project_dir(l.root_path) || '/memory'
           END
      FROM projects.locations l
     WHERE l.location_uuid = location
$$;

CREATE OR REPLACE FUNCTION memory.fill_knowledge_source_root() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.root_path IS NULL AND NEW.root_kind IN ('checkout', 'claude_memory') THEN
        NEW.root_path := memory.derived_knowledge_root(NEW.root_kind, NEW.location_uuid,
                                                       NEW.rel_root, NEW.memory_base);
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_knowledge_sources_fill_root ON memory.knowledge_sources;
CREATE TRIGGER trg_knowledge_sources_fill_root
    BEFORE INSERT OR UPDATE ON memory.knowledge_sources
    FOR EACH ROW EXECUTE FUNCTION memory.fill_knowledge_source_root();
