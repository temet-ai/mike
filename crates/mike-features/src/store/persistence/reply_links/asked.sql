UPDATE memory.reply_links k
   SET asked_at = coalesce(k.asked_at, $3),
       fitted_as = x.fitted_as,
       changed_at = CASE WHEN k.fitted_as IS DISTINCT FROM x.fitted_as AND k.said_as IS NULL
                         THEN $3 ELSE k.changed_at END
  FROM unnest($1::bigint[], $2::text[]) AS x(message_id, fitted_as)
 WHERE k.message_id = x.message_id
