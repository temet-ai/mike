-- Requests stored as a subagent's that carry no agent id (temet-ai/mike#903), oldest first after
-- the cursor. The body is the envelope where there is one: compaction clears request_body of an
-- idle session's rows, and the envelope still holds everything but the messages.
SELECT r.id AS "request_id!", r.session_id AS "session_id!", r.created_at AS "created_at!",
       r.is_tool_loop AS "is_tool_loop!",
       r.human_prompt AS "human_prompt!", r.last_user_message AS "last_user_message!",
       tt.code AS "turn_type!",
       ua.user_agent AS "user_agent?",
       coalesce(r.request_envelope, r.request_body) AS "envelope?",
       r.request_envelope IS NOT NULL AS "messages_apart!"
  FROM requests.requests r
  JOIN requests.turn_origins o ON o.id = r.turn_origin_id AND o.code = 'subagent'
  JOIN requests.turn_types tt ON tt.id = r.turn_type_id
  LEFT JOIN LATERAL (
       SELECT h.pair ->> 1 AS user_agent
         FROM jsonb_array_elements(r.request_headers) AS h(pair)
        WHERE lower(h.pair ->> 0) = 'user-agent'
        LIMIT 1
  ) ua ON TRUE
 WHERE r.created_at >= $1 AND r.created_at < $2
   AND r.claude_code_agent_id IS NULL
   AND (r.created_at, r.id) > ($3, $4)
 ORDER BY r.created_at, r.id
 LIMIT $5
