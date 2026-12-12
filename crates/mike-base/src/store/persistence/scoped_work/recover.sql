WITH expired AS (
    SELECT id FROM state.session_work
     WHERE actor_kind = $1 AND status = 'running' AND claim_expires_at <= now()
     ORDER BY claim_expires_at, id LIMIT 100 FOR UPDATE SKIP LOCKED
)
UPDATE state.session_work w
   SET status = CASE WHEN w.pending_generation > w.claimed_generation THEN 'pending'
                     WHEN w.attempts >= 8 THEN 'failed' ELSE 'pending' END,
       due_at = now() + interval '30 minutes',
       attempts = CASE WHEN w.pending_generation > w.claimed_generation THEN 0 ELSE w.attempts END,
       retry_reason = 'claim_expired_uncertain',
       claim_machine_uuid = NULL, claim_boot_id = NULL, claim_expires_at = NULL,
       updated_at = now()
  FROM expired e WHERE w.id = e.id
