UPDATE memory.lesson_proposal_jobs j
   SET status = 'applied', updated_at = now()
  FROM memory.operator_turns t
  JOIN sessions.sessions s ON s.id = t.session_id
 WHERE t.id = j.worked_turn_id
   AND j.worked_turn_id = $1
   AND j.worked_kind = $2
   AND j.status = 'awaiting_embedding'
   AND s.project_id = $3
   AND (t.reaction IS NULL OR t.reaction NOT IN ('corrected', 'redirected'))
   AND NOT eval.has_seen_excluded(t.session_id, t.end_request_id, coalesce(t.closed_at, now()))
   AND NOT EXISTS (SELECT 1 FROM eval.turn_splits sp
                    WHERE sp.operator_turn_id = t.id AND sp.split = 'holdout')
