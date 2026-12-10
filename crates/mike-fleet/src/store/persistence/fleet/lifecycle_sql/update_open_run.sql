UPDATE launch.runs
   SET project_id = CASE WHEN $2::boolean THEN $3 ELSE project_id END,
       location_uuid = CASE WHEN $2::boolean THEN $4 ELSE location_uuid END,
       backend = $5,
       workspace_ref = COALESCE($6, workspace_ref),
       tab_ref = COALESCE($7, tab_ref)
 WHERE run_id = $1
   AND closed_at IS NULL
RETURNING run_id
