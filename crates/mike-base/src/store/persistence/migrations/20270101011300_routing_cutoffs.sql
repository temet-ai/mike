-- #718: from which chance the callers of blocked_dialog, log_group and docs_agent act on an answer.
-- See 20270101010100_callers_cutoffs.sql for what the values mean.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies (point, axis, cutoffs) VALUES
    ('blocked_dialog', 'which', '{"*": 0}'),
    ('docs_agent', 'architecture', '{"true": 0.5, "false": 0.5}'),
    ('docs_agent', 'guides', '{"true": 0.5, "false": 0.5}'),
    ('docs_agent', 'schema', '{"true": 0.5, "false": 0.5}'),
    ('docs_agent', 'ui_help', '{"true": 0.5, "false": 0.5}'),
    ('log_group', 'same', '{"true": 0.8, "false": 0.2}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs;
