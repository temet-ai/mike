DO $$
DECLARE
    original_path constant text := current_setting('search_path');
    expected constant text := 'CREATE INDEX idx_sessions_machine_recent ON sessions.sessions USING btree (machine_uuid, last_seen DESC, id)';
    actual text;
    valid boolean;
BEGIN
    PERFORM set_config('search_path', 'pg_catalog', true);
    SELECT pg_get_indexdef(indexrelid), indisvalid AND indisready AND indislive
      INTO actual, valid
      FROM pg_index
     WHERE indexrelid = to_regclass('sessions.idx_sessions_machine_recent')
       AND indrelid = 'sessions.sessions'::regclass;

    PERFORM set_config('search_path', original_path, true);
    IF actual IS DISTINCT FROM expected THEN
        RAISE EXCEPTION 'Unexpected or missing sessions.idx_sessions_machine_recent: %', actual
            USING HINT = 'Inspect the index definition before retrying. See docs/SCHEMA.md.';
    END IF;
    IF valid IS NOT TRUE THEN
        RAISE EXCEPTION 'Invalid sessions.idx_sessions_machine_recent'
            USING HINT = 'Check for active builds, repair the index concurrently, then retry. See docs/SCHEMA.md.';
    END IF;
END;
$$;
