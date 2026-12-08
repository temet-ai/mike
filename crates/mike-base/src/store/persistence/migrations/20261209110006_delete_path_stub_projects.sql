-- Project state (#627): delete the stub projects that writers made from a passing folder.
-- A stub is named positively: an absolute project_path, no name, pin, retention or merge,
-- nothing merged into it, and no row in any table with a foreign key to projects.projects
-- (locations and sessions included). The foreign keys are read from pg_constraint when the
-- function runs, so a table added later is covered too. mike: projects (defined, perhaps
-- awaiting their first location), machine: projects and the sentinel are never absolute.
-- Stage B (#663) calls it again once no old writer is left.
CREATE OR REPLACE FUNCTION projects.delete_path_stub_projects() RETURNS bigint
LANGUAGE plpgsql AS $$
DECLARE
    guards text := '';
    fk record;
    deleted bigint;
BEGIN
    FOR fk IN
        SELECT c.conrelid::regclass::text AS tbl, a.attname AS col
          FROM pg_constraint c
          JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
         WHERE c.contype = 'f'
           AND c.confrelid = 'projects.projects'::regclass
           AND array_length(c.conkey, 1) = 1
         ORDER BY 1, 2
    LOOP
        guards := guards || format(' AND NOT EXISTS (SELECT 1 FROM %s r WHERE r.%I = p.id)',
                                   fk.tbl, fk.col);
    END LOOP;
    EXECUTE 'DELETE FROM projects.projects p
              WHERE p.project_path LIKE ''/%''
                AND p.custom_name IS NULL AND NOT p.pinned
                AND p.ttl_override IS NULL AND p.merged_into_id IS NULL' || guards;
    GET DIAGNOSTICS deleted = ROW_COUNT;
    RETURN deleted;
END;
$$;

SELECT projects.delete_path_stub_projects();
