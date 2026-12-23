SELECT ot.closed_at AS "closed_at!",
       left(COALESCE(ot.user_prompt, ''), $3::int) AS "user_prompt!",
       left(COALESCE(said.answer, ''), $3::int) AS "final_text!",
       COALESCE(ot.files_touched, ARRAY[]::text[]) AS "files_touched!"
  FROM (
    SELECT t.id, t.closed_at, t.user_prompt, t.files_touched
      FROM memory.operator_turns t
     WHERE t.session_id = $1
       AND t.closed_at IS NOT NULL
     ORDER BY t.closed_at DESC
     LIMIT $2
  ) ot
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[ot.id]) said ON true
 ORDER BY ot.closed_at DESC
