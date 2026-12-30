-- What the receipts of these cases show. $1: supplies. $2: lessons that stayed back, by the id of their item,
-- given back below zero as in selection_supplies.sql. The columns are those of lesson_step_learning/given.sql.
WITH cases AS MATERIALIZED (
    SELECT g.supplied_item_id AS item_id, i.request_id, g.evidence,
           coalesce(g.applicable AND g.verdict IS DISTINCT FROM 'used', false) AS came_up_by_itself
      FROM decisions.lesson_receipts g
      JOIN memory.supplied_items i ON i.id = g.supplied_item_id
     WHERE g.supplied_item_id = ANY($1)
     UNION ALL
    SELECT -g.item_id, g.request_id, g.evidence, coalesce(g.applicable, false)
      FROM decisions.lesson_candidate_receipts g
     WHERE g.item_id = ANY($2)
)
SELECT c.item_id, (c.evidence ->> 'moment_came')::boolean AS moment_came,
       (c.evidence ->> 'names_seen')::boolean AS names_seen, c.came_up_by_itself,
       EXISTS (SELECT 1 FROM tools.uses u JOIN requests.requests q ON q.id = u.request_id
                WHERE q.operator_turn_id = r.operator_turn_id
                   OR q.operator_turn_id = ANY (f.reply_window_segment_ids)) AS worked
  FROM cases c
  JOIN requests.requests r ON r.id = c.request_id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = r.operator_turn_id
