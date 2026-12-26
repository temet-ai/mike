SELECT t.session_id, t.start_request_id AS message_id, t.user_prompt AS text
  FROM memory.operator_turns t
 WHERE ($1::bigint[] IS NULL OR t.session_id = ANY($1))
   AND t.created_at >= $2
   AND (t.opened_by IS NULL OR t.opened_by = 'operator')
   AND t.user_prompt <> ''
   AND NOT EXISTS (SELECT 1 FROM memory.reply_links k WHERE k.message_id = t.start_request_id)
   AND EXISTS (SELECT 1 FROM memory.operator_turns e
                WHERE e.session_id = t.session_id AND e.start_request_id < t.start_request_id)
 ORDER BY t.start_request_id DESC
 LIMIT $3
