UPDATE decisions.effects e
   SET status = 'delivered',
       receipt = 'message:' || m.message_uuid,
       delivered_at = m.queued_at,
       deliveries = e.deliveries + 1
  FROM mailbox.messages m
  JOIN mailbox.messages p ON p.id = m.in_reply_to_id
 WHERE e.consumer = $1
   AND e.status = 'intended'
   AND e.destination = 'message:' || m.message_uuid || '/parent:' || p.message_uuid
   AND m.reply_origin = 'inferred'
