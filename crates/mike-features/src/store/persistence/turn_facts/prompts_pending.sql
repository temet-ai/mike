SELECT r.id AS request_id, r.session_id, r.human_prompt, r.last_user_message,
       COALESCE(ak.code, 'operator') AS "author!",
       (r.claude_code_agent_id IS NOT NULL) AS "has_agent_id!",
       sent.user_agent AS "user_agent?", sent.origin AS "origin_header?",
       own.session_uuid AS "session_uuid!",
       (c.rule IS NOT DISTINCT FROM 'session' AND EXISTS (
           SELECT 1 FROM memory.operator_turns filed
            WHERE filed.start_request_id = r.id AND filed.opened_by = 'launcher')) AS "filed_as_a_programs!",
       opening.launcher AS "launcher?",
       COALESCE(opening.prompt_present, FALSE) AS "has_brief!"
  FROM requests.requests r
  JOIN requests.turn_types tt ON tt.id = r.turn_type_id AND tt.code = 'user_prompt'
  JOIN requests.turn_origins o ON o.id = r.turn_origin_id
                              AND o.code IN ('primary', 'primary_first')
  LEFT JOIN requests.author_kinds ak ON ak.id = r.author_kind_id
  LEFT JOIN prompt_kinds.classifications c ON c.request_id = r.id
  JOIN sessions.sessions own ON own.id = r.session_id
  LEFT JOIN LATERAL (
       SELECT max(h.pair->>1) FILTER (WHERE lower(h.pair->>0) = 'user-agent') AS user_agent,
              max(h.pair->>1) FILTER (WHERE lower(h.pair->>0) = 'x-session-origin') AS origin
         FROM jsonb_array_elements(r.request_headers) AS h(pair)
  ) sent ON TRUE
  LEFT JOIN LATERAL (
       SELECT s.launcher, la.prompt_present
         FROM sessions.sessions s
         LEFT JOIN LATERAL (
              SELECT l.prompt_present
                FROM launch.launches l
               WHERE l.session_uuid = s.session_uuid
                 AND l.created_at <= r.created_at + interval '1 minute'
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
   AND c.rule IS DISTINCT FROM 'person'
 ORDER BY r.id
