SELECT ot.ended_at AS "closed_at!",
       left(COALESCE(ot.user_prompt, ''), $3::int) AS "user_prompt!",
       left(COALESCE(said.answer, ''), $3::int) AS "final_text!",
       COALESCE(ot.files_touched, ARRAY[]::text[]) AS "files_touched!"
  FROM (
    SELECT t.id, t.created_at, COALESCE(t.closed_at, e.ended_at) AS ended_at, t.user_prompt, t.files_touched
      FROM memory.operator_turns t
      LEFT JOIN requests.requests started ON started.id = t.start_request_id
      LEFT JOIN state.session_turn_ends e ON e.session_id = t.session_id
     WHERE t.session_id = $1
       AND (t.closed_at IS NOT NULL OR e.ended_at >= started.created_at)
     ORDER BY t.created_at DESC
     LIMIT $2
  ) ot
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[ot.id]) said ON true
 ORDER BY ot.created_at DESC
