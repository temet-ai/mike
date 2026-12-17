UPDATE state.session_work
   SET status = 'pending',
       due_at = GREATEST(due_at, now() + make_interval(secs => $6::int)),
       attempts = CASE WHEN pending_generation > claimed_generation THEN 0
                       ELSE GREATEST(attempts - 1, 0) END,
       retry_reason = $5,
       claim_machine_uuid = NULL, claim_boot_id = NULL, claim_expires_at = NULL,
       updated_at = now()
 WHERE id = $1 AND fence = $2
   AND claim_machine_uuid = $3 AND claim_boot_id = $4 AND status = 'running'
