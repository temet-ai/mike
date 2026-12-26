SELECT EXISTS (
    SELECT 1
      FROM state.turn_ends e
     WHERE e.session_id = (SELECT s.id FROM sessions.sessions s WHERE s.session_uuid = $1)
       AND e.known_at >= $2
) AS "holds!"
