UPDATE memory.reply_links k
   SET asked_at = $3,
       fitted_as = x.linked_as,
       changed_at = CASE WHEN x.linked_as IS NOT NULL AND k.said_as IS NULL THEN $3 ELSE k.changed_at END
  FROM unnest($1::bigint[], $2::text[]) AS x(message_id, linked_as)
 WHERE k.message_id = x.message_id
   AND k.asked_at IS NULL
