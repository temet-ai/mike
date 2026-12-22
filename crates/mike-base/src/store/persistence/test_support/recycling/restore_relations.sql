-- Puts the relations named in mike.used back to what mike.contents (record_template.sql) holds for
-- them, and empties or restarts the ones it does not mention.
DO $$
DECLARE
    contents jsonb := current_setting('mike.contents')::jsonb;
    used record;
    column_names text;
BEGIN
    PERFORM set_config('session_replication_role', 'replica', true);
    FOR used IN
        SELECT c.oid, c.relkind, names.name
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
        EXECUTE format('DELETE FROM ONLY %s', used.name);
        CONTINUE WHEN NOT contents ? used.name;
        SELECT string_agg(quote_ident(attname), ', ' ORDER BY attnum) INTO column_names
          FROM pg_attribute
         WHERE attrelid = used.oid AND attnum > 0 AND NOT attisdropped AND attgenerated = '';
        EXECUTE format(
            'INSERT INTO %1$s (%2$s) OVERRIDING SYSTEM VALUE
             SELECT %2$s FROM (
                 SELECT (held.whole).* FROM (
                     SELECT value::%1$s AS whole
                       FROM jsonb_array_elements_text($1) WITH ORDINALITY listed(value, place)
                      ORDER BY place OFFSET 0) held) template_rows',
            used.name, column_names)
          USING contents->used.name;
    END LOOP;
END $$;
