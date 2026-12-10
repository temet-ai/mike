-- Project state, stage C (#664): launch.runs is keyed by project_id and location_uuid. The
-- reconcile trigger and the path column go.
SET LOCAL lock_timeout = '5s';
DROP TRIGGER IF EXISTS trg_runs_reconcile_scope ON launch.runs;
ALTER TABLE launch.runs DROP COLUMN IF EXISTS project_path;
