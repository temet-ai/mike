UPDATE wright.investigations
   SET state = 'failed', ended_at = now(), exit_code = $2, end_reason = $3, refused_output = $4
 WHERE id = $1 AND state IN ('starting', 'running')
RETURNING id
