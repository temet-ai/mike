-- #628: the machine's name is read from projects.machines, by machine_uuid. A build of #628 writes
-- no machine_name; this trigger fills it from the machine row so older builds that still read the
-- column keep working. The column goes in the follow-up once every machine runs #628.
CREATE OR REPLACE FUNCTION memory.skill_installs_fill_machine_name() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.machine_name IS NULL OR btrim(NEW.machine_name) = '' THEN
        SELECT m.name INTO NEW.machine_name
          FROM projects.machines m WHERE m.machine_uuid = NEW.machine_uuid;
        NEW.machine_name := COALESCE(NEW.machine_name, NEW.machine_uuid::text);
    END IF;
    RETURN NEW;
END;
$$;

ALTER TABLE memory.skill_installs ALTER COLUMN machine_name DROP NOT NULL;

DROP TRIGGER IF EXISTS skill_installs_fill_machine_name ON memory.skill_installs;
CREATE TRIGGER skill_installs_fill_machine_name
    BEFORE INSERT OR UPDATE ON memory.skill_installs
    FOR EACH ROW EXECUTE FUNCTION memory.skill_installs_fill_machine_name();

