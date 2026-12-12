SELECT sf.operator_turn_id
  FROM memory.turn_facts f
  JOIN memory.turn_facts sf ON sf.operator_turn_id = ANY(f.reply_window_segment_ids)
 WHERE f.operator_turn_id = $1
 ORDER BY sf.operator_turn_id
 FOR SHARE OF sf
