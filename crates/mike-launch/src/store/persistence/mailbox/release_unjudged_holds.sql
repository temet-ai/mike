UPDATE mailbox.messages m
   SET held_until_turn = false
 WHERE m.held_until_turn
   AND ($1::timestamptz IS NULL OR m.queued_at < $1)
   AND m.sent_request_id IS NULL
   AND m.sent_at IS NULL
   AND m.channel_delivered_at IS NULL
   AND m.consumed_at IS NULL
   AND m.dead_lettered_at IS NULL
   AND NOT EXISTS (
       SELECT 1
         FROM decisions.records r
        WHERE r.point = 'fleet_wake_check'
          AND r.created_at >= m.queued_at - interval '1 hour'
          AND r.message_uuid = m.message_uuid
          AND r.applied = 'held')
