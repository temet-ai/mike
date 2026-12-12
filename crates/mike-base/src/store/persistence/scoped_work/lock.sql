SELECT id
  FROM state.session_work
 WHERE id = $1 AND fence = $2
   AND claim_machine_uuid = $3 AND claim_boot_id = $4
   AND claimed_generation = $5
   AND status = 'running' AND claim_expires_at > now()
 FOR UPDATE
