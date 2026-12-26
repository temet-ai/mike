SELECT count(*) AS "count!",
       max(m.id) AS "newest!",
       (SELECT max(w.queued_at)
          FROM mailbox.messages w
         WHERE w.to_session_id = $1
           AND w.from_session_id IS NULL
           AND starts_with(w.body, $2)) AS last_wake
  FROM mailbox.messages m
 WHERE m.to_session_id = $1
   AND LEAST(m.sent_at, m.channel_delivered_at) <= $3
   AND m.consumed_at IS NULL
   AND m.dead_lettered_at IS NULL
   AND NOT (m.from_session_id IS NULL AND starts_with(m.body, $2))
   AND NOT EXISTS (
       SELECT 1 FROM responses.responses p WHERE p.request_id = m.sent_request_id)
HAVING count(*) > 0
