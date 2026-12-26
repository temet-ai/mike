SELECT EXISTS (
           SELECT 1
             FROM workspace.questions q
             JOIN sessions.sessions a      ON a.id = q.asker_session_id
             LEFT JOIN sessions.sessions t ON t.id = q.to_session_id
            WHERE a.session_uuid = $2
              AND q.state = 'open'
              AND q.blocked
              AND (t.session_uuid = $1 OR (q.run_id = $3 AND q.to_task = $4))
       ) AS "sender_waits!",
       (SELECT count(*)
          FROM mailbox.messages m
          JOIN sessions.sessions t ON t.id = m.to_session_id
          JOIN sessions.sessions f ON f.id = m.from_session_id
         WHERE t.session_uuid = $1
           AND f.session_uuid = $2
           AND m.queued_at > now() - interval '1 day'
           AND m.message_uuid IS DISTINCT FROM $6
           AND m.body = $5) AS "sent_before!",
       (SELECT count(*)
          FROM mailbox.messages m
          JOIN sessions.sessions t ON t.id = m.to_session_id
         WHERE t.session_uuid = $1
           AND m.queued_at > now() - interval '1 day'
           AND m.message_uuid IS DISTINCT FROM $6
           AND m.consumed_at IS NULL
           AND m.sent_at IS NULL
           AND m.dead_lettered_at IS NULL) AS "unread!"
