UPDATE wright.provider_threads
   SET dropped_at = now(), drop_reason = 'expired'
 WHERE machine_uuid = $1
   AND dropped_at IS NULL
   AND last_request_at < now() - make_interval(secs => $2::double precision)
