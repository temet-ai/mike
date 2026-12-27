SELECT k.message_id, k.session_id, k.later_turn_id, k.earlier_turn_id, k.read_as, k.is_quoted,
       k.open_because, k.seconds_after, k.fitted_as, k.asked_at IS NOT NULL AS is_asked,
       t.user_prompt AS text, t.id AS message_turn_id, t.created_at AS said_at,
       decisions.learning_group(k.session_id) AS group_key
  FROM memory.reply_links k
  JOIN memory.operator_turns t ON t.start_request_id = k.message_id
 WHERE k.message_id = ANY($1)
   AND k.later_turn_id IS NOT NULL
   AND k.earlier_turn_id IS NOT NULL
   AND t.created_at IS NOT NULL
   AND decisions.learning_turn_stands(t.id)
   AND decisions.learning_turn_stands(k.later_turn_id)
   AND decisions.learning_turn_stands(k.earlier_turn_id)
 ORDER BY k.message_id
