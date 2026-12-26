WITH session AS (
    SELECT s.id, sent.operator_turn_id,
           coalesce(sent_in.began_at, '-infinity'::timestamptz) AS context_began_at
      FROM sessions.sessions s
      LEFT JOIN requests.requests sent ON sent.id = $1
      LEFT JOIN LATERAL (
           SELECT c.began_at
             FROM state.session_contexts c
            WHERE c.session_id = s.id
              AND c.began_at <= sent.created_at
            ORDER BY c.began_at DESC, c.id DESC
            LIMIT 1) sent_in ON true
     WHERE s.session_uuid = $5
)
INSERT INTO memory.supplied_items
       (session_id, request_id, item_kind, topic, route, chance, item_text)
SELECT s.id, $1, 'topic', u.topic, u.route, 1.0, u.item_text
  FROM UNNEST($2::text[], $3::text[], $4::text[]) AS u(topic, route, item_text)
 CROSS JOIN session s
 WHERE NOT EXISTS (
       SELECT 1
         FROM memory.supplied_items seen
         JOIN requests.requests carrier ON carrier.id = seen.request_id
        WHERE seen.session_id = s.id
          AND seen.item_kind = 'topic'
          AND seen.topic = u.topic
          AND seen.route = u.route
          AND (seen.request_id = $1
               OR (u.route <> 'proxy'
                   AND (carrier.operator_turn_id = s.operator_turn_id
                        OR (NOT $6::bool AND seen.supplied_at >= s.context_began_at)))))
