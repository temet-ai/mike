-- #630: a located session on another project than its location's cannot be repaired here without
-- moving its copies, so the migration stops and names it; project_state::place::move_session is
-- the fix. Then validate.
SET LOCAL lock_timeout = '5s';
DO $$
DECLARE
    mismatched bigint;
    first_ids text;
BEGIN
    SELECT count(*), string_agg(id::text, ', ' ORDER BY id) FILTER (WHERE rn <= 10)
      INTO mismatched, first_ids
      FROM (SELECT s.id, row_number() OVER (ORDER BY s.id) AS rn
              FROM sessions.sessions s
              JOIN projects.locations l ON l.location_uuid = s.location_uuid
             WHERE s.project_id <> l.project_id) m;
    IF mismatched > 0 THEN
        RAISE EXCEPTION '% located sessions have another project than their location (first ids: %); move them with project_state::place::move_session',
            mismatched, first_ids;
    END IF;
END;
$$;
ALTER TABLE sessions.sessions VALIDATE CONSTRAINT sessions_location_project_fkey;
