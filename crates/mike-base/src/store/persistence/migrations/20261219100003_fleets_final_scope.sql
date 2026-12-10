-- Project state, stage B (#663): the final reconciliation of launch.fleets before stage B stops
-- reading project_path. Rows on a merged-away project move to the live target; rows with a
-- path and no id are resolved again, and location_uuid is filled on its own wherever the
-- path is exactly one live location's root of the row's project. What still names no
-- project is copied into projects.retired_scoped_rows and kept in place with project_id and
-- location_uuid NULL ("no project"): deleting would cascade to run records and fleet events.
-- The trigger is recreated to also refresh the display path when a stage B writer changes
-- the ids without naming the path.
SET LOCAL lock_timeout = '5s';
SET LOCAL mike.scope_writer = 'migration';

UPDATE launch.fleets r
   SET project_id = p.merged_into_id
  FROM projects.projects p
 WHERE p.id = r.project_id AND p.merged_into_id IS NOT NULL;

UPDATE launch.fleets
   SET project_id = projects.resolve_scope_path(project_path)
 WHERE project_path IS NOT NULL AND project_id IS NULL;

UPDATE launch.fleets r
   SET location_uuid = found.location
  FROM (SELECT x.fleet_uuid, projects.resolve_scope_location(x.project_path) AS location
          FROM launch.fleets x
         WHERE x.project_path IS NOT NULL AND x.location_uuid IS NULL) found
  JOIN projects.locations l ON l.location_uuid = found.location
  JOIN projects.projects lp ON lp.id = l.project_id
 WHERE r.fleet_uuid = found.fleet_uuid
   AND (r.project_id IS NULL OR COALESCE(lp.merged_into_id, lp.id) = r.project_id);

UPDATE launch.fleets r
   SET project_id = COALESCE(lp.merged_into_id, lp.id)
  FROM projects.locations l
  JOIN projects.projects lp ON lp.id = l.project_id
 WHERE l.location_uuid = r.location_uuid AND r.project_id IS NULL;

INSERT INTO projects.retired_scoped_rows (table_name, row_key, row, reason)
SELECT 'launch.fleets', r.fleet_uuid::text, to_jsonb(r), projects.scope_path_reason(r.project_path)
  FROM launch.fleets r
 WHERE r.project_path IS NOT NULL AND r.project_id IS NULL
ON CONFLICT (table_name, row_key) DO NOTHING;

UPDATE launch.fleets SET location_uuid = NULL
 WHERE project_id IS NULL AND location_uuid IS NOT NULL;

DROP TRIGGER IF EXISTS trg_fleets_reconcile_scope ON launch.fleets;
CREATE TRIGGER trg_fleets_reconcile_scope
    BEFORE INSERT OR UPDATE OF project_path, project_id, location_uuid ON launch.fleets
    FOR EACH ROW EXECUTE FUNCTION projects.reconcile_scope_row('located');
