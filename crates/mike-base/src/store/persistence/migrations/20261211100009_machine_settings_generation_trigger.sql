-- #629: a write to config.machine_settings bumps the settings_in_force generation only when it adds
-- or removes a row or changes a value.
SET LOCAL lock_timeout = '5s';

DROP TRIGGER IF EXISTS trg_machine_settings_in_force_generation ON config.machine_settings;
CREATE TRIGGER trg_machine_settings_in_force_generation
    AFTER INSERT OR DELETE ON config.machine_settings
    FOR EACH ROW EXECUTE FUNCTION memory.bump_change_generation('settings_in_force');

DROP TRIGGER IF EXISTS trg_machine_settings_in_force_generation_upd ON config.machine_settings;
CREATE TRIGGER trg_machine_settings_in_force_generation_upd
    AFTER UPDATE ON config.machine_settings
    FOR EACH ROW WHEN ((OLD.machine_uuid, OLD.key, OLD.value)
                       IS DISTINCT FROM (NEW.machine_uuid, NEW.key, NEW.value))
    EXECUTE FUNCTION memory.bump_change_generation('settings_in_force');
