WITH stale AS (
    SELECT w.id
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id = w.session_id
      JOIN sessions.session_lifecycle lc ON lc.session_id = s.id
      LEFT JOIN sessions.session_goals sg ON sg.session_id = s.id
     WHERE w.actor_kind = 'roster_side_call' AND w.actor_instance = 'default'
       AND w.purpose = 'identity' AND w.status = 'pending'
       AND (w.input_closed_at <= now() - make_interval(hours => $1::int)
            OR COALESCE(s.kind, 'unknown') <> ALL($2::text[])
            OR lc.lifecycle = 'ended'
            OR (sg.set_by IS DISTINCT FROM 'side-call' AND sg.updated_at >= w.input_changed_at))
     ORDER BY w.due_at, w.id LIMIT 100 FOR UPDATE OF w SKIP LOCKED
)
UPDATE state.session_work w
   SET status = 'waiting', processed_generation = w.pending_generation,
       last_result = 'no_longer_due', retry_reason = '', updated_at = now()
  FROM stale s WHERE w.id = s.id
