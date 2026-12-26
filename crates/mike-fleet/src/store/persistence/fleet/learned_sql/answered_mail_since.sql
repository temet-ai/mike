WITH seats AS MATERIALIZED (
    SELECT DISTINCT ON (s.id) s.id AS session_id, l.run_id, l.seat
      FROM launch.launches l
      JOIN sessions.sessions s ON s.session_uuid = l.session_uuid
     WHERE l.run_id IS NOT NULL
       AND l.seat IS NOT NULL
       AND l.seat !~* '(coordinator|acceptance)'
     ORDER BY s.id, l.id
)
SELECT m.id AS "message_id!",
       m.message_uuid AS "message_uuid!",
       m.body AS "body!",
       m.queued_at AS "queued_at!",
       m.to_session_id AS "to_session_id!",
       t.run_id AS "run_id!",
       f.seat AS "sender_seat!",
       a.message_uuid AS "reply_id!",
       a.queued_at AS "replied_at!",
       before.completed_at AS "sender_stopped_at?",
       after.created_at AS "sender_resumed_at?",
       EXISTS (SELECT 1
                 FROM workspace.questions w
                WHERE w.asker_session_id = m.from_session_id
                  AND w.to_session_id = m.to_session_id
                  AND w.blocked
                  AND w.created_at <= m.queued_at + interval '1 minute'
                  AND (w.settled_at IS NULL OR w.settled_at >= m.queued_at)) AS "was_blocked!",
       r.state AS "state?",
       r.question_set AS "variant?",
       r.answers -> 'wake' ->> 'choice' AS "answer?"
  FROM mailbox.messages m
  JOIN seats t ON t.session_id = m.to_session_id
  JOIN seats f ON f.session_id = m.from_session_id AND f.run_id = t.run_id
  JOIN LATERAL (
        SELECT x.message_uuid, x.queued_at
          FROM mailbox.messages x
         WHERE x.in_reply_to_id = m.id
           AND x.from_session_id = m.to_session_id
           AND x.to_session_id = m.from_session_id
         ORDER BY x.queued_at
         LIMIT 1
       ) a ON true
  LEFT JOIN LATERAL (
        SELECT q.completed_at
          FROM requests.requests q
         WHERE q.session_id = m.from_session_id
           AND q.completed_at IS NOT NULL
           AND q.created_at < a.queued_at
         ORDER BY q.created_at DESC, q.id DESC
         LIMIT 1
       ) before ON true
  LEFT JOIN LATERAL (
        SELECT q.created_at
          FROM requests.requests q
         WHERE q.session_id = m.from_session_id
           AND q.created_at >= a.queued_at
         ORDER BY q.created_at, q.id
         LIMIT 1
       ) after ON true
  LEFT JOIN LATERAL (
        SELECT NULLIF(d.state, '{}'::jsonb) AS state, d.question_set, d.answers
          FROM decisions.records d
         WHERE d.point = 'fleet_wake_check'
           AND d.mode = 'on'
           AND d.message_uuid = m.message_uuid
         ORDER BY d.id DESC
         LIMIT 1
       ) r ON true
 WHERE m.queued_at >= $1
   AND m.in_reply_to_id IS NULL
 ORDER BY m.id
