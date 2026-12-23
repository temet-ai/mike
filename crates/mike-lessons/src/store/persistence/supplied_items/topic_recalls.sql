SELECT i.id AS "item_id!", i.topic AS "topic!",
       recalled.request_id IS NOT NULL AS "came!", next_turn.id IS NOT NULL AS "followed!"
  FROM unnest($1::bigint[], $2::bigint[]) AS asked(item_id, last_turn_id)
  JOIN memory.supplied_items i ON i.id = asked.item_id AND i.item_kind = 'topic'
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN requests.requests r ON r.id = i.request_id
  LEFT JOIN LATERAL (
       SELECT t.id
         FROM memory.operator_turns t
        WHERE t.session_id = i.session_id AND t.id > asked.last_turn_id
        ORDER BY t.created_at, t.id
        LIMIT 1) next_turn ON true
  LEFT JOIN LATERAL (
       SELECT b.request_id
         FROM requests.injected_blocks b
         JOIN memory.operator_turns t ON t.start_request_id = b.request_id
         JOIN requests.requests n ON n.id = b.request_id
        WHERE b.session_uuid = s.session_uuid
          AND b.source = 'proxy-recall'
          AND t.id > r.operator_turn_id
          AND t.id <= coalesce(next_turn.id, asked.last_turn_id)
          AND CASE b.carrier
              WHEN 'proxy' THEN n.transformation_manifest->'stages' @> jsonb_build_array(
                   jsonb_build_object('stage', 'recall_injector', 'outcome', 'applied',
                       'resolved_parameters', jsonb_build_object('topics', jsonb_build_array(i.topic))))
              WHEN 'client' THEN strpos(n.last_user_message, '[topic: ' || i.topic || ']') > 0
              ELSE false END
        LIMIT 1) recalled ON true
