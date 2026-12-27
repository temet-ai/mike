UPDATE memory.lesson_proposal_jobs j
   SET status = 'applied', updated_at = now()
 WHERE j.worked_turn_id = $1
   AND j.worked_kind = $2
   AND j.status = 'awaiting_embedding'
   AND EXISTS (SELECT 1 FROM memory.worked_proof(j.worked_turn_id, $3, $4))
