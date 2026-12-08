-- #628: a followup's fixer machine is a machine uuid. Backfilled from the text name, matched
-- against the machine's name or the hostname it started with. The trigger keeps the two columns in
-- step while older builds still write only the text: a name fills the uuid, a uuid fills the name,
-- and clearing either clears both.
ALTER TABLE wright.followups
    ADD COLUMN IF NOT EXISTS fixer_machine_uuid uuid REFERENCES projects.machines (machine_uuid);

UPDATE wright.followups f
   SET fixer_machine_uuid = m.machine_uuid
  FROM projects.machines m
 WHERE f.fixer_machine IS NOT NULL
   AND f.fixer_machine_uuid IS NULL
   AND (lower(m.name) = lower(f.fixer_machine) OR lower(m.host_name) = lower(f.fixer_machine));

CREATE OR REPLACE FUNCTION wright.followups_fill_fixer_machine() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        IF NEW.fixer_machine IS NULL AND OLD.fixer_machine IS NOT NULL
           AND NEW.fixer_machine_uuid IS NOT DISTINCT FROM OLD.fixer_machine_uuid THEN
            NEW.fixer_machine_uuid := NULL;
        ELSIF NEW.fixer_machine_uuid IS NULL AND OLD.fixer_machine_uuid IS NOT NULL
           AND NEW.fixer_machine IS NOT DISTINCT FROM OLD.fixer_machine THEN
            NEW.fixer_machine := NULL;
        END IF;
    END IF;
    IF NEW.fixer_machine_uuid IS NULL AND NEW.fixer_machine IS NOT NULL THEN
        SELECT m.machine_uuid INTO NEW.fixer_machine_uuid
          FROM projects.machines m
         WHERE lower(m.name) = lower(NEW.fixer_machine)
            OR lower(m.host_name) = lower(NEW.fixer_machine)
         ORDER BY (lower(m.name) = lower(NEW.fixer_machine)) DESC
         LIMIT 1;
    ELSIF NEW.fixer_machine_uuid IS NOT NULL
          AND (NEW.fixer_machine IS NULL
               OR (TG_OP = 'UPDATE' AND NEW.fixer_machine_uuid IS DISTINCT FROM OLD.fixer_machine_uuid
                   AND NEW.fixer_machine IS NOT DISTINCT FROM OLD.fixer_machine)) THEN
        SELECT m.name INTO NEW.fixer_machine
          FROM projects.machines m WHERE m.machine_uuid = NEW.fixer_machine_uuid;
    END IF;
    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS followups_fill_fixer_machine ON wright.followups;
CREATE TRIGGER followups_fill_fixer_machine
    BEFORE INSERT OR UPDATE ON wright.followups
    FOR EACH ROW EXECUTE FUNCTION wright.followups_fill_fixer_machine();
