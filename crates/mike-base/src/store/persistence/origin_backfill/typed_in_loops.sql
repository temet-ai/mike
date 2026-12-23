-- Prompts typed into a running tool loop that start no turn (temet-ai/mike#574, #903): main lane, no
-- agent id, author operator, and either one of the two lead-ins ($3, $4) or a prompt id that neither
-- the main-lane request before it nor the newest turn before it carries.
WITH typed AS MATERIALIZED (
    SELECT r.id, r.session_id, r.created_at, r.human_prompt, r.last_user_message,
           r.request_headers, r.claude_code_prompt_id AS prompt_id
      FROM requests.requests r
      JOIN requests.turn_origins o ON o.id = r.turn_origin_id AND o.code IN ('primary', 'primary_first')
      JOIN requests.turn_types tt ON tt.id = r.turn_type_id AND tt.code = 'tool_loop'
      JOIN requests.author_kinds ak ON ak.id = r.author_kind_id AND ak.code = 'operator'
     WHERE r.created_at >= $1 AND r.created_at < $2
       AND r.claude_code_agent_id IS NULL
       AND NOT EXISTS (SELECT 1 FROM memory.operator_turns t WHERE t.start_request_id = r.id)
)
SELECT t.id AS "request_id!", t.session_id AS "session_id!", t.created_at AS "created_at!",
       t.human_prompt AS "human_prompt!", t.last_user_message AS "last_user_message!",
       ua.user_agent AS "user_agent?"
  FROM typed t
  LEFT JOIN LATERAL (
       SELECT p.claude_code_prompt_id AS prompt_id
         FROM requests.requests p
         JOIN requests.turn_origins po ON po.id = p.turn_origin_id AND po.code IN ('primary', 'primary_first')
        WHERE p.session_id = t.session_id
          AND p.created_at <= t.created_at
          AND p.id < t.id
          AND p.claude_code_agent_id IS NULL
        ORDER BY p.created_at DESC, p.id DESC
        LIMIT 1
  ) before ON TRUE
  LEFT JOIN LATERAL (
       SELECT s.claude_code_prompt_id AS prompt_id
         FROM memory.operator_turns ot
         JOIN requests.requests s ON s.id = ot.start_request_id
        WHERE ot.session_id = t.session_id
          AND ot.start_request_id < t.id
        ORDER BY ot.start_request_id DESC
        LIMIT 1
  ) opened ON TRUE
  LEFT JOIN LATERAL (
       SELECT h.pair ->> 1 AS user_agent
         FROM jsonb_array_elements(t.request_headers) AS h(pair)
        WHERE lower(h.pair ->> 0) = 'user-agent'
        LIMIT 1
  ) ua ON TRUE
 WHERE starts_with(ltrim(t.human_prompt, E' \t\r\n'), $3)
    OR starts_with(ltrim(t.human_prompt, E' \t\r\n'), $4)
    OR (t.prompt_id IS NOT NULL
        AND t.prompt_id IS DISTINCT FROM before.prompt_id
        AND t.prompt_id IS DISTINCT FROM opened.prompt_id)
 ORDER BY t.id
