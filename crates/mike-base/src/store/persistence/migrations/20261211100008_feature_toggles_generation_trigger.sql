-- #629: a write to config.feature_toggles bumps the settings_in_force generation only when it adds
-- or removes a row or changes enabled or operator_set.
SET LOCAL lock_timeout = '5s';

DROP TRIGGER IF EXISTS trg_feature_toggles_in_force_generation ON config.feature_toggles;
CREATE TRIGGER trg_feature_toggles_in_force_generation
    AFTER INSERT OR DELETE ON config.feature_toggles
    FOR EACH ROW EXECUTE FUNCTION memory.bump_change_generation('settings_in_force');

DROP TRIGGER IF EXISTS trg_feature_toggles_in_force_generation_upd ON config.feature_toggles;
CREATE TRIGGER trg_feature_toggles_in_force_generation_upd
    AFTER UPDATE ON config.feature_toggles
    FOR EACH ROW WHEN ((OLD.key, OLD.enabled, OLD.operator_set)
                       IS DISTINCT FROM (NEW.key, NEW.enabled, NEW.operator_set))
    EXECUTE FUNCTION memory.bump_change_generation('settings_in_force');
