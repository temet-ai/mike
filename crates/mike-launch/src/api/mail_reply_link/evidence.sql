WITH sends AS (
    SELECT u.id, u.session_id, u.created_at, left(u.input ->> 'message', 300) AS head,
           CASE WHEN u.input ->> 'in_reply_to' ~* '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$'
                THEN (u.input ->> 'in_reply_to')::uuid END AS parent
      FROM tools.uses u
     WHERE u.tool_name = 'mcp__mike__send_session_message'
       AND u.created_at >= $1
       AND jsonb_typeof(u.input) = 'object'
       AND NOT u.input ? 'thread_id'
       AND (u.input ? 'in_reply_to' OR btrim(coalesce(u.input ->> 'subject', '')) <> '')
),
by_call AS (
    SELECT DISTINCT ON (m.id)
           m.id, m.message_uuid, m.queued_at, m.body, m.from_session_id, m.to_session_id,
           s.parent, 'tool_use:' || s.id AS source_key, 'sender' AS stated_by
      FROM sends s
      JOIN mailbox.messages m
        ON m.from_session_id = s.session_id
       AND left(m.body, 300) = s.head
       AND m.queued_at BETWEEN s.created_at - interval '5 minutes' AND s.created_at + interval '10 minutes'
      LEFT JOIN mailbox.messages p ON p.message_uuid = s.parent
     WHERE m.reply_origin IS DISTINCT FROM 'inferred'
       AND ((s.parent IS NULL AND m.in_reply_to_id IS NULL)
            OR (m.in_reply_to_id = p.id
                AND p.from_session_id = m.to_session_id
                AND p.to_session_id = m.from_session_id))
     ORDER BY m.id, s.id
),
by_origin AS (
    SELECT m.id, m.message_uuid, m.queued_at, m.body, m.from_session_id, m.to_session_id,
           p.message_uuid AS parent, 'message:' || m.message_uuid AS source_key,
           m.reply_origin AS stated_by
      FROM mailbox.messages m
      JOIN mailbox.messages p
        ON p.id = m.in_reply_to_id
       AND p.from_session_id = m.to_session_id
       AND p.to_session_id = m.from_session_id
     WHERE m.reply_origin IN ('sender', 'reply_action')
       AND m.queued_at >= $1
       AND NOT EXISTS (SELECT 1 FROM by_call c WHERE c.id = m.id)
),
stated AS (
    SELECT * FROM by_call
     UNION ALL
    SELECT * FROM by_origin
),
linkers AS (
    SELECT DISTINCT from_session_id FROM stated WHERE parent IS NOT NULL
)
SELECT r.message_uuid, r.queued_at, r.body, r.from_session_id,
       decisions.learning_group(r.from_session_id) AS group_key,
       r.parent, r.source_key, r.stated_by, sent.last_sent_at, got.received
  FROM stated r
 CROSS JOIN LATERAL (
       SELECT max(x.queued_at) AS last_sent_at
         FROM mailbox.messages x
        WHERE x.from_session_id = r.from_session_id
          AND x.to_session_id = r.to_session_id
          AND x.queued_at < r.queued_at) sent
 CROSS JOIN LATERAL (
       SELECT jsonb_agg(jsonb_build_object('id', x.message_uuid, 'queued_at', x.queued_at, 'body', x.body)
                        ORDER BY x.queued_at, x.id) AS received
         FROM (SELECT x.id, x.message_uuid, x.queued_at, x.body
                 FROM mailbox.messages x
                WHERE x.to_session_id = r.from_session_id
                  AND x.from_session_id = r.to_session_id
                  AND x.queued_at < r.queued_at
                  AND x.queued_at >= r.queued_at - interval '24 hours'
                ORDER BY x.queued_at DESC, x.id DESC
                LIMIT 8) x) got
 WHERE got.received IS NOT NULL
   AND (r.parent IS NOT NULL
        OR EXISTS (SELECT 1 FROM linkers l WHERE l.from_session_id = r.from_session_id))
 ORDER BY r.queued_at, r.id
