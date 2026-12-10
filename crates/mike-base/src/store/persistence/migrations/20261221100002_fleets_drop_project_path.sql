-- Project state, stage C (#664): launch.fleets is keyed by project_id and location_uuid. The
-- reconcile trigger, the path index (fleets_project_created serves the per-project listing)
-- and the path column go.
SET LOCAL lock_timeout = '5s';
DROP TRIGGER IF EXISTS trg_fleets_reconcile_scope ON launch.fleets;
DROP INDEX IF EXISTS launch.idx_launch_fleets_project_created;
ALTER TABLE launch.fleets DROP COLUMN IF EXISTS project_path;
