-- #629: the generation of the shared settings tables (config.settings, config.machine_settings,
-- config.feature_toggles). A running mike records the generation it has loaded and is behind
-- while that is below this row. The row-level triggers in the next three migrations bump it
-- through memory.bump_change_generation, only on a real change of value.
INSERT INTO memory.change_generations (name) VALUES ('settings_in_force')
ON CONFLICT (name) DO NOTHING;
