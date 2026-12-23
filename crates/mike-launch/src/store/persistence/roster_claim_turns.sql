SELECT s.session_id AS "session_id!", ot.closed_at AS "closed_at!",
       ot.user_prompt AS "user_prompt!",
       left(COALESCE(said.answer, ''), $3::int) AS "final_text!",
       ot.files_touched AS "files_touched!"
  FROM unnest($1::bigint[]) AS s(session_id)
  JOIN LATERAL (
    SELECT ot.id, ot.closed_at,
           left(COALESCE(ot.user_prompt, ''), $3::int) AS user_prompt,
           COALESCE(ot.files_touched, ARRAY[]::text[]) AS files_touched
      FROM memory.operator_turns ot
     WHERE ot.session_id = s.session_id AND ot.closed_at IS NOT NULL
     ORDER BY ot.closed_at DESC, ot.id DESC LIMIT $2
  ) ot ON true
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[ot.id]) said ON true
 ORDER BY s.session_id, ot.closed_at
