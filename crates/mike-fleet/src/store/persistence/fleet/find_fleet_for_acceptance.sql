SELECT f.id, f.fleet_uuid, f.slug, f.project_path, f.project_id, f.location_uuid, f.state, f.definition,
       f.missing, f.run_id, f.start_report, f.created_by, f.created_at,
       f.updated_at, f.ready_at, f.started_at, f.finished_at
  FROM sessions.sessions s
  JOIN projects.projects sp ON sp.id = s.project_id
  JOIN launch.fleets f ON f.project_id IS NOT NULL
  JOIN projects.projects fp ON fp.id = f.project_id
                           AND COALESCE(fp.merged_into_id, fp.id) = COALESCE(sp.merged_into_id, sp.id)
 WHERE s.session_uuid = $1
   AND lower(btrim(f.acceptance_session)) = $1::text
 ORDER BY f.created_at DESC, f.id DESC
 LIMIT 1
