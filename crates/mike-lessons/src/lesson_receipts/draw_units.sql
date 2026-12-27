-- Each draw between sending a held lesson and keeping it back, with what the session then did.
-- program: the prompt it was drawn for came from a program and not from a person.
-- The dice are thrown once for a lesson in a context, and once more for the steps after its tools. One that
-- is kept back is held again at the next prompt and drawn again with the same result, while one that went out
-- is not. So only the first draw counts, or the group that was kept back would count the same throw many times.
-- A chosen lesson that a draw could keep back ('model_need') was never held, so it is not one of these.
WITH first AS (
    SELECT DISTINCT ON (d.session_id, d.context_id, d.lesson_id, d.stage = 'step') d.*
      FROM decisions.lesson_draws d
     WHERE d.stage NOT IN ('legacy', 'model_need') AND d.chance > 0 AND d.chance < 1
     ORDER BY d.session_id, d.context_id, d.lesson_id, d.stage = 'step', d.drawn_at, d.id
)
SELECT d.stage, f.prompt_kind = 'launcher' AS program, decisions.learning_group(d.session_id) AS session,
       d.chance, d.drawn, o.censored, o.orders, o.bans, o.names_moment, o.did, o.broke, o.came_up,
       o.did_before, o.told, o.delivered, o.reached_otherwise, o.did_later, o.broke_later
  FROM first d
  LEFT JOIN decisions.lesson_draw_outcomes o ON o.draw_id = d.id
  LEFT JOIN requests.requests r ON r.id = o.request_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
 WHERE d.drawn_at >= $1
   AND NOT eval.is_excluded(d.session_id, r.operator_turn_id)
