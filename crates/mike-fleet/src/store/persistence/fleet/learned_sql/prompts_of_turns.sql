SELECT t.id, t.user_prompt
  FROM memory.operator_turns t
 WHERE t.id = ANY ($1)
   AND t.opened_by = 'operator'
   AND t.user_prompt IS NOT NULL
