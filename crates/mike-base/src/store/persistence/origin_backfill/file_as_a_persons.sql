-- Files turns ($1) that a rule took for a program's as the operator's again, for good: rule 'person'
-- keeps every later pass away from them. Verdicts they have stay, and their search rows are built anew.
WITH turns AS (
    UPDATE memory.operator_turns t
       SET opened_by = 'operator',
           embedded_at = CASE WHEN t.opened_by = 'operator' THEN t.embedded_at END
     WHERE t.id = ANY($1::bigint[]) AND t.opened_by IN ('operator', 'launcher')
 RETURNING t.id, t.start_request_id
), facts AS (
    UPDATE memory.turn_facts f
       SET prompt_kind = 'genuine', prompt_rule = NULL
      FROM turns WHERE f.operator_turn_id = turns.id
), classes AS (
    UPDATE prompt_kinds.classifications c
       SET kind_id = k.id, rule = 'person'
      FROM turns, prompt_kinds.kinds k
     WHERE c.request_id = turns.start_request_id AND k.code = 'operator'
)
SELECT id AS "id!" FROM turns
