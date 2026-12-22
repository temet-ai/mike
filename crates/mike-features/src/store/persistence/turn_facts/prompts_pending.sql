SELECT r.id AS request_id, r.session_id, r.human_prompt, r.last_user_message,
       COALESCE(ak.code, 'operator') AS "author!",
       (r.claude_code_agent_id IS NOT NULL) AS "has_agent_id!",
       ua.user_agent AS "user_agent?",
       opening.launcher AS "launcher?",
       COALESCE(opening.prompt_present, FALSE) AS "has_brief!"
  FROM requests.requests r
  JOIN requests.turn_types tt ON tt.id = r.turn_type_id AND tt.code = 'user_prompt'
  JOIN requests.turn_origins o ON o.id = r.turn_origin_id
                              AND o.code IN ('primary', 'primary_first')
  LEFT JOIN requests.author_kinds ak ON ak.id = r.author_kind_id
  LEFT JOIN prompt_kinds.classifications c ON c.request_id = r.id
  LEFT JOIN LATERAL (
       SELECT h.pair->>1 AS user_agent
         FROM jsonb_array_elements(r.request_headers) AS h(pair)
        WHERE lower(h.pair->>0) = 'user-agent'
        LIMIT 1
  ) ua ON TRUE
  LEFT JOIN LATERAL (
       SELECT s.launcher, la.prompt_present
         FROM sessions.sessions s
         LEFT JOIN LATERAL (
              SELECT l.prompt_present
                FROM launch.launches l
               WHERE l.session_uuid = s.session_uuid
               ORDER BY l.created_at, l.id
               LIMIT 1
         ) la ON TRUE
        WHERE s.id = r.session_id
          AND o.code = 'primary_first'
          AND NOT EXISTS (
              SELECT 1
                FROM memory.operator_turns t
               WHERE t.session_id = r.session_id
                 AND t.start_request_id < r.id)
  ) opening ON TRUE
 WHERE r.session_id = ANY($1)
   AND (c.id IS NULL OR c.classifier_version IS DISTINCT FROM $2)
 ORDER BY r.id
