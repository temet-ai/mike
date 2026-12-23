INSERT INTO memory.supplied_items
       (session_id, request_id, item_kind, thread_id, card_hash, route, score, chance, item_text)
SELECT s.id, $1, 'card', k.thread_id, c.hash,
       CASE WHEN c.proxy THEN 'proxy' ELSE k.carrier END,
       k.score, k.chance, k.card_text
  FROM UNNEST($2::text[], $3::bool[], $5::integer[]) AS c(hash, proxy, copies)
  JOIN sessions.sessions s ON s.session_uuid = $4
  LEFT JOIN LATERAL state.current_context(s.id) now ON true
  JOIN LATERAL (
       SELECT ks.thread_id, ks.carrier, ks.score, ks.chance, ks.card_text
         FROM memory.keeper_supplies ks
        WHERE ks.session_uuid = $4
          AND ks.block_hash = c.hash
          AND ks.card_text IS NOT NULL
        ORDER BY ks.created_at DESC, ks.id DESC
        LIMIT 1) k ON true
 CROSS JOIN LATERAL (
       SELECT count(*) AS times
         FROM memory.keeper_supplies ks
        WHERE ks.session_uuid = $4
          AND ks.block_hash = c.hash
          AND ks.card_text IS NOT NULL
          AND ks.carrier <> 'proxy') offered
 CROSS JOIN LATERAL (
       SELECT count(*) FILTER (WHERE seen.request_id = $1) AS on_this_request,
              count(*) FILTER (WHERE seen.route <> 'proxy') AS in_session,
              count(*) FILTER (WHERE seen.route <> 'proxy'
                                 AND seen.supplied_at >= coalesce(now.began_at, '-infinity'))
                  AS in_context
         FROM memory.supplied_items seen
        WHERE seen.session_id = s.id
          AND seen.card_hash = c.hash) seen
 WHERE seen.on_this_request = 0
   AND (c.proxy
        OR (seen.in_session < offered.times
            AND ($6::bool OR seen.in_context < c.copies)))
