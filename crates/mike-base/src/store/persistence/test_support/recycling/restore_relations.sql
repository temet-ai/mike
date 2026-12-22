-- Puts the relations named in mike.used back to what mike.contents (record_template.sql) holds for
-- them, and empties or restarts the ones it does not mention. mike.restored is false afterwards when
-- the rows went back in another physical order, which a query without ORDER BY would show.
--
-- Rows written after a DELETE can land on any page with room. When that changed their order, the
-- table is truncated and filled again, unless the planner had statistics on it, which that resets.
DO $$
DECLARE
    contents jsonb := current_setting('mike.contents')::jsonb;
    used record;
    column_names text;
    emptying text;
    held_rows jsonb;
    in_order boolean;
    restored boolean := true;
BEGIN
    PERFORM set_config('session_replication_role', 'replica', true);
    FOR used IN
        SELECT c.oid, c.relkind, c.reltuples, names.name
          FROM unnest(current_setting('mike.used')::text[]) names(name)
          JOIN pg_class c ON c.oid = names.name::regclass
    LOOP
        IF used.relkind = 'S' THEN
            PERFORM CASE WHEN contents ? used.name
                         THEN setval(seqrelid, (contents->>used.name)::bigint)
                         ELSE setval(seqrelid, seqstart, false) END
               FROM pg_sequence WHERE seqrelid = used.oid;
            CONTINUE;
        END IF;
        IF NOT contents ? used.name THEN
            EXECUTE format('DELETE FROM ONLY %s', used.name);
            CONTINUE;
        END IF;
        SELECT string_agg(quote_ident(attname), ', ' ORDER BY attnum) INTO column_names
          FROM pg_attribute
         WHERE attrelid = used.oid AND attnum > 0 AND NOT attisdropped AND attgenerated = '';
        FOREACH emptying IN ARRAY ARRAY['DELETE FROM ONLY %s', 'TRUNCATE ONLY %s'] LOOP
            EXECUTE format(emptying, used.name);
            EXECUTE format(
                'INSERT INTO %1$s (%2$s) OVERRIDING SYSTEM VALUE
                 SELECT %2$s FROM (
                     SELECT (held.whole).* FROM (
                         SELECT value::%1$s AS whole
                           FROM jsonb_array_elements_text($1) WITH ORDINALITY listed(value, place)
                          ORDER BY place OFFSET 0) held) template_rows',
                used.name, column_names)
              USING contents->used.name;
            EXECUTE format('SELECT jsonb_agg(t::text ORDER BY t.ctid) FROM ONLY %s t', used.name)
               INTO held_rows;
            in_order := held_rows = contents->used.name;
            EXIT WHEN in_order OR used.reltuples >= 0;
        END LOOP;
        restored := restored AND in_order;
    END LOOP;
    PERFORM set_config('mike.restored', restored::text, false);
END $$;
