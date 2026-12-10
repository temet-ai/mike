SELECT f.id AS "id!", f.fleet_uuid AS "fleet_uuid!", f.slug AS "slug!",
       COALESCE(l.root_path, p.project_path, '') AS "display_path!",
       f.project_id, f.location_uuid, f.state AS "state!", f.definition AS "definition!",
       f.missing AS "missing!", f.run_id, f.start_report, f.created_by,
       f.created_at AS "created_at!", f.updated_at AS "updated_at!", f.ready_at, f.started_at,
       f.finished_at
  FROM launch.launches ln
  JOIN launch.fleets f ON f.run_id = ln.run_id
  LEFT JOIN projects.locations l ON l.location_uuid = f.location_uuid
  LEFT JOIN projects.projects p ON p.id = f.project_id
 WHERE ln.session_uuid = $1
 ORDER BY ln.created_at DESC, ln.id DESC, f.id DESC
 LIMIT 1
