SELECT s.id AS "session_id!",
       COALESCE(new.answered, false) AS "landed!",
       COALESCE(new.answer_due, false) AS "answer_due!",
       COALESCE(new.through > c.last_checked_at, true) AS "ended_since_check!",
       new.through AS "through?"
  FROM launch.conditions c
  JOIN sessions.sessions s ON s.session_uuid = $2
  LEFT JOIN LATERAL (
      SELECT bool_or(e.answered) AS answered,
             bool_or(NOT e.answered) AS answer_due,
             max(e.known_at) AS through
        FROM state.turn_ends e
       WHERE e.session_id = s.id
         AND e.known_at >= GREATEST(c.not_before, $3::timestamptz)
         AND e.known_at > COALESCE(c.judged_through, '-infinity')
  ) new ON true
 WHERE c.id = $1
