WITH given AS MATERIALIZED (
    SELECT DISTINCT (g.one #>> '{}')::bigint AS id FROM jsonb_array_elements($(turns)) g (one)
)
SELECT jsonb_build_object('turn_id', t.id, 'prompt', left(t.user_prompt, $(most)), 'closing', left(said.answer, $(most)))
  FROM given
  JOIN memory.operator_turns t ON t.id = given.id
  LEFT JOIN memory.turn_answers(ARRAY(SELECT id FROM given)) said ON said.turn_id = t.id;
