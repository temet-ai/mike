INSERT INTO memory.search_events
    (caller_session_uuid, created_at, tool, query, kind_filter, returned, rerank_state)
VALUES ($1::uuid, $2::timestamptz, $3::text, $4::text, $5::text, $6::jsonb, $7::text)
RETURNING id AS "id!"
