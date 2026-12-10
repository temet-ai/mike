SELECT r.run_id AS "run_id!", r.project_id, r.location_uuid,
       COALESCE(l.root_path, p.project_path) AS display_path,
       r.backend AS "backend!", r.workspace_ref, r.tab_ref, r.created_at AS "created_at!",
       r.closed_at
  FROM launch.runs r
  LEFT JOIN projects.locations l ON l.location_uuid = r.location_uuid
  LEFT JOIN projects.projects p ON p.id = r.project_id
 WHERE r.run_id = $1
