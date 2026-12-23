SELECT i.id AS "item_id!", i.topic AS "topic!",
       CASE WHEN next_turn.request_id IS NOT NULL THEN recalled.request_id IS NOT NULL END AS "delivered?"
  FROM memory.supplied_items i
  JOIN sessions.sessions s ON s.id = i.session_id
  JOIN requests.requests r ON r.id = i.request_id
  LEFT JOIN LATERAL (
       SELECT t.start_request_id AS request_id
         FROM memory.operator_turns t
        WHERE t.session_id = i.session_id AND t.id > r.operator_turn_id
        ORDER BY t.id
        LIMIT 1) next_turn ON true
  LEFT JOIN LATERAL (
       SELECT b.request_id
         FROM requests.injected_blocks b
         JOIN requests.requests n ON n.id = b.request_id
        WHERE b.session_uuid = s.session_uuid
          AND b.request_id = next_turn.request_id
          AND b.source = 'proxy-recall'
          AND CASE b.carrier
              WHEN 'proxy' THEN EXISTS (
                   SELECT 1
                     FROM jsonb_array_elements(n.transformation_manifest->'stages') AS st(stage)
                    WHERE st.stage->>'stage' = 'recall_injector'
                      AND st.stage->>'outcome' = 'applied'
                      AND st.stage->'resolved_parameters'->'topics' ? i.topic)
              WHEN 'client' THEN strpos(n.last_user_message, '[topic: ' || i.topic || ']') > 0
              ELSE false END
        LIMIT 1) recalled ON true
 WHERE i.id = ANY($1)
   AND i.item_kind = 'topic'
