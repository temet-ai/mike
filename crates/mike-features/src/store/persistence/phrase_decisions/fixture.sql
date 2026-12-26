WITH request AS (
        INSERT INTO requests.requests
            (id, session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id, created_at)
        OVERRIDING SYSTEM VALUE VALUES
            (77, 1, 1, 1, '/v1/messages', true, 0, false, 1, '{}', '', '', 1, 1, now())
    )
INSERT INTO requests.diagnostics
    (request_id, category, analyzer, advice, matched_text, match_range, other_hits, created_at)
SELECT 77, 'avoiding_work', 'avoiding_work', 'do it', 'for now', jsonb_build_array(at, at + 7), '3',
       '2026-12-01 10:00:00.123456Z'
  FROM unnest(ARRAY[10, 40]) AS at
