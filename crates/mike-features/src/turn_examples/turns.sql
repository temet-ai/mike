SELECT t.id, decisions.learning_group(t.session_id) AS group_key
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
 WHERE t.closed_at >= $1
   AND t.id > $2
   AND f.next_state IN ('resolved', 'none_session_settled')
   AND t.final_assistant_text <> ''
   AND decisions.learning_judged_turn_stands(t.id)
 ORDER BY t.id
 LIMIT $3
