SELECT t.id AS turn_id, t.session_id, t.created_at, t.user_prompt,
       decisions.learning_group(t.session_id) AS group_key
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
 WHERE t.created_at >= $1
   AND t.opened_by = 'operator'
   AND f.prompt_kind = 'genuine'
   AND NOT sessions.a_program_drives(t.session_id)
   AND NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                    WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL)
   AND char_length(t.user_prompt) <= 1500
   AND t.user_prompt ~* '(\m(i|we)\M[^.!?\n]{0,30}\m(said|told you|asked you|say|ask you|tell you)\M|\myou were\M[^.!?\n]{0,12}\m(told|asked|supposed|meant)\M)[^.!?\n]{0,60}\m(push|merge|commit|deploy|pr|pull request)'
 ORDER BY t.id
