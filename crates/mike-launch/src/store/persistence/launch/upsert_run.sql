INSERT INTO launch.runs AS r (run_id, project_id, location_uuid, backend, workspace_ref, tab_ref)
VALUES ($1, $2, $3, $4, $5, $6)
ON CONFLICT (run_id) DO UPDATE
   SET project_id    = CASE WHEN $7::boolean THEN EXCLUDED.project_id ELSE r.project_id END,
       location_uuid = CASE WHEN $7::boolean THEN EXCLUDED.location_uuid ELSE r.location_uuid END,
       backend       = EXCLUDED.backend,
       workspace_ref = COALESCE(EXCLUDED.workspace_ref, r.workspace_ref),
       tab_ref       = COALESCE(EXCLUDED.tab_ref, r.tab_ref),
       closed_at     = NULL
