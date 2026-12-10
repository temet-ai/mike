-- Project state, stage C (#664): a checkout or claude_memory knowledge source stores no
-- absolute root; memory.knowledge_source_roots derives it from the location. Only an
-- absolute source stores root_path. The stage B fill trigger goes, and the classify trigger
-- clears root_path whenever it classifies a row as checkout or claude_memory, so a writer
-- that still sends a path is stored relative.
SET LOCAL lock_timeout = '5s';

DROP TRIGGER IF EXISTS trg_knowledge_sources_fill_root ON memory.knowledge_sources;
DROP FUNCTION IF EXISTS memory.fill_knowledge_source_root();
DROP FUNCTION IF EXISTS memory.derived_knowledge_root(text, uuid, text, text);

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
    IF NEW.root_kind IN ('checkout', 'claude_memory') THEN
        NEW.root_path := NULL;
    END IF;
    RETURN NEW;
END;
$$;

UPDATE memory.knowledge_sources
   SET root_path = NULL
 WHERE root_kind IN ('checkout', 'claude_memory') AND root_path IS NOT NULL;

ALTER TABLE memory.knowledge_sources DROP CONSTRAINT IF EXISTS knowledge_sources_root_path_absolute_only;
ALTER TABLE memory.knowledge_sources
    ADD CONSTRAINT knowledge_sources_root_path_absolute_only
    CHECK ((root_kind = 'absolute') = (root_path IS NOT NULL));
