-- Describes in mike.contents what a freshly migrated template holds, by relation name: the rows of
-- every table small enough to be restored, and the last value of every sequence that was used.
DO $$
DECLARE
    held record;
    held_rows jsonb;
    contents jsonb;
BEGIN
    SELECT coalesce(jsonb_object_agg(name, last_value), '{}') INTO contents
      FROM (SELECT format('%I.%I', n.nspname, c.relname) AS name,
                   pg_sequence_last_value(s.seqrelid) AS last_value
              FROM pg_sequence s
              JOIN pg_class c ON c.oid = s.seqrelid
              JOIN pg_namespace n ON n.oid = c.relnamespace) used
     WHERE last_value IS NOT NULL;

    FOR held IN
        SELECT c.oid, format('%I.%I', n.nspname, c.relname) AS name
          FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE c.relkind = 'r' AND c.oid >= 16384
         ORDER BY c.oid
    LOOP
        CONTINUE WHEN pg_relation_size(held.oid) NOT BETWEEN 1 AND 9 * 8192;
        EXECUTE format('SELECT jsonb_agg(t::text ORDER BY t.ctid) FROM ONLY %s t', held.name)
           INTO held_rows;
        CONTINUE WHEN held_rows IS NULL;
        contents := contents || jsonb_build_object(held.name, held_rows);
    END LOOP;

    PERFORM set_config('mike.contents', contents::text, false);
END $$;
