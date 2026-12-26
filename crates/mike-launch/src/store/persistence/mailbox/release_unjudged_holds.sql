WITH unjudged AS (
    SELECT m.id, m.queued_at < now() - interval '5 minutes' AS is_old
      FROM mailbox.messages m
     WHERE m.held_until_turn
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
), released AS (
    UPDATE mailbox.messages m
       SET held_until_turn = false
      FROM unjudged u
     WHERE m.id = u.id AND u.is_old
    RETURNING m.id
)
SELECT (SELECT count(*) FROM released) AS "released!",
       (SELECT count(*) FROM unjudged WHERE NOT is_old) AS "too_young!"
