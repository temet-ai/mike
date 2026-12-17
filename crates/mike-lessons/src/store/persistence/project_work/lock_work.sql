SELECT 1
  FROM state.project_work w
  JOIN state.boots b ON b.id = w.boot_id AND b.machine_uuid = w.machine_uuid
 WHERE w.id = $1 AND w.fence = $2 AND w.machine_uuid = $3 AND w.boot_id = $4
   AND w.closed_at IS NULL AND w.expires_at > clock_timestamp() AND b.stopped_at IS NULL
   FOR UPDATE OF w
