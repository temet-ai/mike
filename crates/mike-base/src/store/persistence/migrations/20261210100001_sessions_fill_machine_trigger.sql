-- #630: a located session row written with no machine takes its location's machine. Binaries
-- older than #630 write location_uuid without machine_uuid; this keeps their writes valid under
-- the keys that follow. #665 drops it once every machine runs #630.
SET LOCAL lock_timeout = '5s';
CREATE OR REPLACE FUNCTION sessions.fill_machine_from_location() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.location_uuid IS NOT NULL AND NEW.machine_uuid IS NULL THEN
        SELECT l.machine_uuid INTO NEW.machine_uuid
          FROM projects.locations l
         WHERE l.location_uuid = NEW.location_uuid;
    END IF;
    RETURN NEW;
END;
$$;
DROP TRIGGER IF EXISTS sessions_fill_machine_from_location ON sessions.sessions;
CREATE TRIGGER sessions_fill_machine_from_location
    BEFORE INSERT OR UPDATE OF location_uuid, machine_uuid ON sessions.sessions
    FOR EACH ROW EXECUTE FUNCTION sessions.fill_machine_from_location();
