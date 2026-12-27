WITH looked_at AS (
    SELECT t.id
      FROM memory.operator_turns t
     WHERE t.closed_at >= $1 AND t.id > $2
     UNION
    SELECT o.operator_turn_id
      FROM decisions.opportunities o
     WHERE o.point IN ('turn_judge', 'correction_classifier')
       AND o.first_asked_at >= $1
       AND o.origin = 'live' AND o.eligibility = 'eligible'
       AND o.operator_turn_id > $2
)
SELECT t.id, decisions.learning_group(t.session_id) AS group_key
  FROM looked_at l
  JOIN memory.operator_turns t ON t.id = l.id
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
 WHERE t.closed_at IS NOT NULL
   AND f.next_state IN ('resolved', 'none_session_settled')
   AND t.final_assistant_text <> ''
   AND decisions.learning_judged_turn_stands(t.id)
 ORDER BY t.id
 LIMIT $3
