WITH RECURSIVE looked_at AS MATERIALIZED (
    SELECT t.id
      FROM memory.operator_turns t
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      JOIN sessions.sessions s ON s.id = t.session_id
     WHERE t.id < $2 AND t.closed_at < $1
       AND f.prompt_kind IN ('genuine', 'launcher')
       AND s.kind IN ('interactive', 'stage', 'unknown')
       -- Evidence can be committed before the examples or the checkpoint.
       -- Only the saved cursor proves this version finished a page.
     ORDER BY t.id DESC
     LIMIT $3
