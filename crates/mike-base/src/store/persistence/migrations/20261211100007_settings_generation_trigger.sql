-- #629: a write to config.settings bumps the settings_in_force generation only when it adds or
-- removes a row or changes a value. An equal-value upsert still moves updated_at and bumps nothing.
SET LOCAL lock_timeout = '5s';

DROP TRIGGER IF EXISTS trg_settings_in_force_generation ON config.settings;
CREATE TRIGGER trg_settings_in_force_generation
    AFTER INSERT OR DELETE ON config.settings
    FOR EACH ROW EXECUTE FUNCTION memory.bump_change_generation('settings_in_force');

DROP TRIGGER IF EXISTS trg_settings_in_force_generation_upd ON config.settings;
CREATE TRIGGER trg_settings_in_force_generation_upd
    AFTER UPDATE ON config.settings
    FOR EACH ROW WHEN ((OLD.key, OLD.value) IS DISTINCT FROM (NEW.key, NEW.value))
    EXECUTE FUNCTION memory.bump_change_generation('settings_in_force');
