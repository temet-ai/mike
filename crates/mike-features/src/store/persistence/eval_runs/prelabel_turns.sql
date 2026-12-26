WITH standing AS MATERIALIZED (
    SELECT t.id, t.session_id, t.user_prompt, n.user_prompt AS next_prompt, wanted.place
      FROM unnest($1::bigint[]) WITH ORDINALITY AS wanted (id, place)
      JOIN memory.operator_turns t ON t.id = wanted.id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      LEFT JOIN memory.operator_turns n ON n.id = f.next_genuine_turn_id
     WHERE NOT eval.is_excluded(t.session_id, t.id)
       AND (n.id IS NULL OR NOT eval.is_excluded(n.session_id, n.id))
     ORDER BY wanted.place
     LIMIT $2
)
SELECT s.id AS turn_id, s.session_id, coalesce(s.user_prompt, '') AS user_prompt,
       said.answer AS closing_reply, coalesce(s.next_prompt, '') AS next_prompt
  FROM standing s
  LEFT JOIN memory.turn_answers(ARRAY(SELECT id FROM standing)) said ON said.turn_id = s.id
 ORDER BY s.place
