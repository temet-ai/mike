UPDATE wright.investigations
   SET state = 'finished', ended_at = now(), exit_code = $2, end_reason = NULL
 WHERE id = $1 AND state IN ('starting', 'running')
RETURNING compares
