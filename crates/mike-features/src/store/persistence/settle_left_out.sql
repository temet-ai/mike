WITH left_out AS (
    SELECT w.id, state.judged_kind(s.kind) AS judged
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id = w.session_id
     WHERE w.actor_kind = $1 AND w.status = 'pending'
       AND w.input_changed_at < now() - interval '1 minute'
       AND (NOT state.judged_kind(s.kind)
            OR NOT EXISTS (SELECT 1 FROM sessions.session_lifecycle l
                            WHERE l.session_id = w.session_id
                              AND l.last_active_at > now() - interval '24 hours'))
     ORDER BY w.due_at, w.id LIMIT $2 FOR UPDATE OF w SKIP LOCKED
)
UPDATE state.session_work w
   SET status = 'waiting',
       last_result = CASE WHEN o.judged THEN 'session_quiet' ELSE 'session_kind' END,
       retry_reason = '', attempts = 0, updated_at = now()
  FROM left_out o WHERE w.id = o.id
