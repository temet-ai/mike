SELECT r.id AS request_id, r.session_id, r.human_prompt, r.last_user_message,
       COALESCE(ak.code, 'operator') AS "author!",
       (r.claude_code_agent_id IS NOT NULL) AS "has_agent_id!",
       ua.user_agent AS "user_agent?",
       NULL::text AS "launcher?",
       FALSE AS "has_brief!"
  FROM memory.operator_turns t
  JOIN requests.requests r ON r.id = t.start_request_id
  LEFT JOIN requests.author_kinds ak ON ak.id = r.author_kind_id
  LEFT JOIN LATERAL (
       SELECT h.pair->>1 AS user_agent
         FROM jsonb_array_elements(r.request_headers) AS h(pair)
        WHERE lower(h.pair->>0) = 'user-agent'
        LIMIT 1
  ) ua ON TRUE
 WHERE t.session_id = ANY($1)
   AND t.opened_by = 'operator'
   AND NOT EXISTS (
       SELECT 1
         FROM prompt_kinds.classifications c
        WHERE c.request_id = r.id
          AND c.classifier_version = $2)
 ORDER BY r.id
