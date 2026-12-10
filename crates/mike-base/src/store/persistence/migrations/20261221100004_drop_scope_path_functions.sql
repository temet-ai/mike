-- Project state, stage C (#664): the functions that served only the dropped project_path
-- columns of rules.rules, launch.fleets and launch.runs. projects.retired_scoped_rows stays:
-- `mike project show --unresolved` reads it.
SET LOCAL lock_timeout = '2s';
DROP FUNCTION IF EXISTS projects.reconcile_scope_row();
DROP FUNCTION IF EXISTS projects.retire_scoped_row(text, text, jsonb, text);
DROP FUNCTION IF EXISTS projects.scope_display_path(bigint, uuid);
DROP FUNCTION IF EXISTS projects.scope_path_reason(text);
DROP FUNCTION IF EXISTS projects.resolve_scope_location(text);
DROP FUNCTION IF EXISTS projects.resolve_scope_path(text);
