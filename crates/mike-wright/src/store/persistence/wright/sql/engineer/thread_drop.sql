UPDATE wright.provider_threads
   SET dropped_at = now(), drop_reason = $2
 WHERE finding_id = $1 AND dropped_at IS NULL
