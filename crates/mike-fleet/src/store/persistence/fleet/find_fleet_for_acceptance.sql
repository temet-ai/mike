SELECT f.id AS "id!", f.fleet_uuid AS "fleet_uuid!", f.slug AS "slug!",
       COALESCE(l.root_path, p.project_path, '') AS "display_path!",
       f.project_id, f.location_uuid, f.state AS "state!", f.definition AS "definition!",
       f.missing AS "missing!", f.run_id, f.start_report, f.created_by,
       f.created_at AS "created_at!", f.updated_at AS "updated_at!", f.ready_at, f.started_at,
       f.finished_at
  FROM sessions.sessions s
  JOIN projects.projects sp ON sp.id = s.project_id
  JOIN launch.fleets f ON f.project_id IS NOT NULL
  JOIN projects.projects fp ON fp.id = f.project_id
                           AND COALESCE(fp.merged_into_id, fp.id) = COALESCE(sp.merged_into_id, sp.id)
  LEFT JOIN projects.locations l ON l.location_uuid = f.location_uuid
  LEFT JOIN projects.projects p ON p.id = f.project_id
 WHERE s.session_uuid = $1
   AND lower(btrim(f.acceptance_session)) = $1::text
 ORDER BY f.created_at DESC, f.id DESC
 LIMIT 1
