SELECT EXISTS (
    SELECT 1
      FROM memory.operator_turns t
      JOIN sessions.sessions s ON s.id = t.session_id
     WHERE t.id = $1
       AND s.project_id = $2
       AND t.reaction IS DISTINCT FROM 'corrected')
