SELECT ot.id, ot.opened_by, left(ot.user_prompt, 300) AS opening,
       ot.final_assistant_text, ot.files_touched
  FROM memory.operator_turns ot
 WHERE ot.id = ANY($1::bigint[])
 ORDER BY ot.created_at, ot.id
