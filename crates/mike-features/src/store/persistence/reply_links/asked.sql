UPDATE memory.reply_links k
   SET asked_at = coalesce(k.asked_at, $2)
 WHERE k.message_id = ANY($1)
