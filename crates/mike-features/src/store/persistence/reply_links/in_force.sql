SELECT k.message_id, k.turn_id, k.says, k.is_open, k.changed_at
  FROM memory.reply_links_v k
 WHERE k.session_id = ANY($1)
   AND (k.source <> 'order' OR k.is_open)
