-- #626 change C: the drops, one per migration when change C moves them into migrations/. They
-- assume change B has already redefined every object that names them: the view
-- eval.turn_population_v, the triggers trg_turn_facts_semantic_turn_sources_inserted and
-- trg_turn_facts_semantic_turn_sources_reclassified on memory.turn_facts, the trigger
-- trg_rc_channels_row_changed_update on remote_control.channels, and the seat-memory function
-- that takes an array of session uuids.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.turn_facts
    DROP COLUMN IF EXISTS session_class,
    DROP COLUMN IF EXISTS session_class_rule;

DROP FUNCTION IF EXISTS runtime."session_activity"(bigint);

ALTER TABLE remote_control.channels DROP COLUMN IF EXISTS client_version;
