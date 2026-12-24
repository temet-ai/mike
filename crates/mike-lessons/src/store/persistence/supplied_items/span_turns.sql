SELECT ot.id, ot.opened_by, left(ot.user_prompt, 300) AS opening,
       said.answer, ot.files_touched
  FROM memory.operator_turns ot
  LEFT JOIN memory.turn_answers($1) said ON said.turn_id = ot.id
 WHERE ot.id = ANY($1::bigint[])
 ORDER BY ot.created_at, ot.id
