SELECT COALESCE(n.user_prompt ~ '\[Image[ :#]', false) AS has_picture,
       f.interrupted OR f.aborted AS interrupted,
       f.checks_failed,
       COALESCE(t.tool_error_count, 0) AS tool_errors
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  LEFT JOIN memory.operator_turns n ON n.id = f.next_genuine_turn_id
 WHERE t.id = $1
