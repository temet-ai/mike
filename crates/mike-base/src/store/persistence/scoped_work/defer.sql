UPDATE state.session_work
   SET status = CASE WHEN pending_generation > claimed_generation THEN 'pending'
                     WHEN attempts >= 8 THEN 'failed' ELSE 'pending' END,
       due_at = CASE WHEN pending_generation > claimed_generation THEN due_at
                     ELSE now() + make_interval(secs => LEAST(86400, 1800 * (2 ^ LEAST(6, attempts - 1)))::int) END,
       attempts = CASE WHEN pending_generation > claimed_generation THEN 0 ELSE attempts END,
       retry_reason = $5,
       claim_machine_uuid = NULL, claim_boot_id = NULL, claim_expires_at = NULL,
       updated_at = now()
 WHERE id = $1 AND fence = $2
   AND claim_machine_uuid = $3 AND claim_boot_id = $4 AND status = 'running'
