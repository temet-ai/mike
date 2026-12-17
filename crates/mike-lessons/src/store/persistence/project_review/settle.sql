UPDATE state.project_work
   SET read_judged_at = $3, read_item_id = $4,
       due_at = now() + make_interval(secs => $5::float8), attempts = 0, waits = 0,
       last_error = NULL, last_result = $6, last_completed_at = now(),
       machine_uuid = NULL, boot_id = NULL, expires_at = NULL, updated_at = now()
 WHERE id = $1 AND fence = $2
