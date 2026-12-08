WITH session AS (
    SELECT s.id, coalesce(c.began_at, '-infinity'::timestamptz) AS context_began_at
      FROM sessions.sessions s
      LEFT JOIN LATERAL state.current_context(s.id) c ON true
     WHERE s.session_uuid = $5
)
INSERT INTO memory.supplied_items
       (session_id, request_id, item_kind, topic, route, chance, item_text)
SELECT s.id, $1, 'topic', u.topic, u.route, 1.0, u.item_text
  FROM UNNEST($2::text[], $3::text[], $4::text[]) AS u(topic, route, item_text)
 CROSS JOIN session s
 WHERE NOT EXISTS (
       SELECT 1 FROM memory.supplied_items seen
        WHERE seen.session_id = s.id
          AND seen.item_kind = 'topic'
          AND seen.topic = u.topic
          AND seen.route = u.route
          AND (seen.request_id = $1
               OR (u.route <> 'proxy' AND NOT $6::bool
                   AND seen.supplied_at >= s.context_began_at)))
