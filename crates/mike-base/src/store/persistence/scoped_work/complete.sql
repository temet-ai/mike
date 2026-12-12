UPDATE state.session_work
   SET processed_generation = GREATEST(processed_generation, $3),
       status = CASE WHEN pending_generation > $3 THEN 'pending' ELSE 'waiting' END,
       due_at = GREATEST(due_at, now() + make_interval(secs => $6::int)),
       attempts = 0, retry_reason = '',
       checkpoint_turn_id = $4, last_result = $5, last_completed_at = now(),
       claim_machine_uuid = NULL, claim_boot_id = NULL, claim_expires_at = NULL,
       updated_at = now()
 WHERE id = $1 AND fence = $2 AND status = 'running' AND claimed_generation = $3
