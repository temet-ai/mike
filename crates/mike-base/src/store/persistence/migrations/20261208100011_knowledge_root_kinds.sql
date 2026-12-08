-- Project state (#627): a knowledge source's root is derived from its location.
--   checkout:      the location root joined with rel_root ('' is the root itself);
--   claude_memory: memory_base || '/' || projects.claude_project_dir(location root) || '/memory',
--                  memory_base being the machine's <claude_home>/projects;
--   absolute:      root_path as stored (outside the checkout, or no location).
-- root_path stays written for binaries that still read it. memory.knowledge_source_roots
-- gives the effective root. Writers of the project state set
-- `mike.scope_writer = 'project_state'` and write the kind themselves; for any other writer
-- the trigger classifies the row from its shape whenever root_path or location_uuid changes.
ALTER TABLE memory.knowledge_sources
    ADD COLUMN IF NOT EXISTS root_kind text
        CHECK (root_kind IN ('checkout', 'claude_memory', 'absolute')),
    ADD COLUMN IF NOT EXISTS rel_root text,
    ADD COLUMN IF NOT EXISTS memory_base text;

CREATE OR REPLACE FUNCTION memory.classify_knowledge_root(location uuid, root text,
    OUT root_kind text, OUT rel_root text, OUT memory_base text)
LANGUAGE sql STABLE AS $$
    WITH loc AS (
        SELECT rtrim(l.root_path, '/') AS base,
               '/' || projects.claude_project_dir(l.root_path) || '/memory' AS memory_tail
          FROM projects.locations l WHERE l.location_uuid = location
    )
    SELECT k.root_kind, k.rel_root, k.memory_base
      FROM (SELECT 1) one
      LEFT JOIN LATERAL (
          SELECT CASE
                   WHEN rtrim(root, '/') = loc.base OR starts_with(root, loc.base || '/')
                     THEN 'checkout'
                   WHEN length(root) > length(loc.memory_tail)
                        AND right(root, length(loc.memory_tail)) = loc.memory_tail
                     THEN 'claude_memory'
                   ELSE 'absolute'
                 END AS root_kind,
                 CASE
                   WHEN rtrim(root, '/') = loc.base THEN ''
                   WHEN starts_with(root, loc.base || '/')
                     THEN rtrim(substr(root, length(loc.base) + 2), '/')
                 END AS rel_root,
                 CASE
                   WHEN NOT (rtrim(root, '/') = loc.base OR starts_with(root, loc.base || '/'))
                        AND length(root) > length(loc.memory_tail)
                        AND right(root, length(loc.memory_tail)) = loc.memory_tail
                     THEN left(root, length(root) - length(loc.memory_tail))
                 END AS memory_base
            FROM loc
      ) k ON true
$$;

CREATE OR REPLACE FUNCTION memory.classify_knowledge_source_row() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    kind record;
BEGIN
    IF current_setting('mike.scope_writer', true) IS NOT DISTINCT FROM 'project_state' THEN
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

UPDATE memory.knowledge_sources s
   SET (root_kind, rel_root, memory_base) =
       (SELECT COALESCE(k.root_kind, 'absolute'), k.rel_root, k.memory_base
          FROM memory.classify_knowledge_root(s.location_uuid, s.root_path) k)
 WHERE s.root_kind IS NULL;

DROP TRIGGER IF EXISTS trg_knowledge_sources_classify_root ON memory.knowledge_sources;
CREATE TRIGGER trg_knowledge_sources_classify_root
    BEFORE INSERT OR UPDATE OF root_path, location_uuid ON memory.knowledge_sources
    FOR EACH ROW EXECUTE FUNCTION memory.classify_knowledge_source_row();

CREATE OR REPLACE VIEW memory.knowledge_source_roots AS
SELECT s.source_uuid,
       CASE s.root_kind
         WHEN 'checkout' THEN
           CASE WHEN s.rel_root = '' THEN rtrim(l.root_path, '/')
                ELSE rtrim(l.root_path, '/') || '/' || s.rel_root END
         WHEN 'claude_memory' THEN
           s.memory_base || '/' || projects.claude_project_dir(l.root_path) || '/memory'
         ELSE s.root_path
       END AS effective_root
  FROM memory.knowledge_sources s
  LEFT JOIN projects.locations l ON l.location_uuid = s.location_uuid;
