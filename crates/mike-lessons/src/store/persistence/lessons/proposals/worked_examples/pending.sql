SELECT j.candidate AS find, j.proposed AS draft, j.model, j.cost_usd, j.generation_id
  FROM memory.lesson_proposal_jobs j
 WHERE j.worked_turn_id IS NOT NULL
   AND j.status = 'awaiting_embedding'
   AND j.next_attempt_at <= now()
 ORDER BY j.updated_at, j.id
 LIMIT $1
