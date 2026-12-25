-- An answer of several passes read the cache first in its first pass, and leaves the next request
-- what its last pass read and wrote. How long that lives is taken from the whole answer, because
-- a later pass writes its few tokens for five minutes only.
WITH main_origins AS (
    SELECT id FROM requests.turn_origins WHERE code IN ('primary', 'primary_first')
)
SELECT rs.id                                                   AS "response_id!",
       r.id                                                    AS "request_id!",
       r.session_id                                            AS "session_id!",
       r.model,
       r.created_at                                            AS "created_at!",
       CASE WHEN r.last_user_message LIKE '%Mail from %'
              OR r.last_user_message LIKE '%<channel source="mike"%' THEN 'mail'
            ELSE ak.code END                                   AS "woken_by!",
       COALESCE(responses.token_count(now_pass.usage, 'cache_read_input_tokens'), 0)     AS "cache_read!",
       COALESCE(responses.token_count(now_pass.usage, 'cache_creation_input_tokens'), 0) AS "cache_creation!",
       COALESCE(responses.token_count(now_pass.usage, 'input_tokens'), 0)                AS "input!",
       COALESCE((rs.token_usage -> 'cache_creation' ->> 'ephemeral_1h_input_tokens')::bigint, 0) AS "creation_1h!",
       COALESCE((rs.token_usage -> 'cache_creation' ->> 'ephemeral_5m_input_tokens')::bigint, 0) AS "creation_5m!",
       p.id                                                    AS "prev_request_id!",
       p.model                                                 AS prev_model,
       p.completed_at                                          AS "prev_done_at!",
       p.cache_read                                            AS "prev_cache_read!",
       p.cache_creation                                        AS "prev_cache_creation!",
       p.creation_1h                                           AS "prev_creation_1h!",
       p.creation_5m                                           AS "prev_creation_5m!"
  FROM responses.responses rs
  JOIN requests.requests r ON r.id = rs.request_id
  JOIN requests.author_kinds ak ON ak.id = r.author_kind_id
  CROSS JOIN LATERAL (SELECT responses.first_pass(rs.token_usage) AS usage) now_pass
  CROSS JOIN LATERAL (
        SELECT q.id, q.model, qs.completed_at,
               COALESCE(responses.token_count(last_pass.usage, 'cache_read_input_tokens'), 0)     AS cache_read,
               COALESCE(responses.token_count(last_pass.usage, 'cache_creation_input_tokens'), 0) AS cache_creation,
               COALESCE((qs.token_usage -> 'cache_creation' ->> 'ephemeral_1h_input_tokens')::bigint, 0) AS creation_1h,
               COALESCE((qs.token_usage -> 'cache_creation' ->> 'ephemeral_5m_input_tokens')::bigint, 0) AS creation_5m
          FROM requests.requests q
          JOIN responses.responses qs ON qs.request_id = q.id
          CROSS JOIN LATERAL (SELECT responses.last_pass(qs.token_usage) AS usage) last_pass
         WHERE q.session_id = r.session_id
           AND q.created_at < r.created_at
           AND q.turn_origin_id IN (SELECT id FROM main_origins)
           AND q.claude_code_agent_id IS NULL
           AND qs.response_status = 200
         ORDER BY q.created_at DESC, q.id DESC
         LIMIT 1
  ) p
 WHERE rs.id > $1
   AND rs.id <= $2
   AND rs.response_status = 200
   AND rs.cache_creation_input_tokens > $3
   AND r.turn_origin_id IN (SELECT id FROM main_origins)
   AND r.claude_code_agent_id IS NULL
 ORDER BY rs.id
