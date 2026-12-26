SELECT DISTINCT k.session_id
  FROM memory.reply_links k
  JOIN memory.turn_facts f ON f.operator_turn_id IN (k.later_turn_id, k.earlier_turn_id)
 WHERE k.changed_at >= $1
   AND f.built_at < k.changed_at
 LIMIT $2
