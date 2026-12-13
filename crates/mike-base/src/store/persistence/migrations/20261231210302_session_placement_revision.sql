SET LOCAL lock_timeout = '2s';

CREATE SEQUENCE sessions.placement_revision_seq AS bigint;

ALTER TABLE sessions.sessions ADD COLUMN placement_revision bigint NOT NULL DEFAULT 0;
ALTER TABLE sessions.sessions ALTER COLUMN placement_revision
    SET DEFAULT nextval('sessions.placement_revision_seq');

CREATE FUNCTION sessions.advance_placement_revision() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    NEW.placement_revision := nextval('sessions.placement_revision_seq');
    RETURN NEW;
END;
$$;

CREATE TRIGGER trg_advance_placement_revision
    BEFORE UPDATE OF project_id, location_uuid, project_resolution, machine_uuid ON sessions.sessions
    FOR EACH ROW
    WHEN ((OLD.project_id, OLD.location_uuid, OLD.project_resolution, OLD.machine_uuid)
          IS DISTINCT FROM (NEW.project_id, NEW.location_uuid, NEW.project_resolution, NEW.machine_uuid))
    EXECUTE FUNCTION sessions.advance_placement_revision();
