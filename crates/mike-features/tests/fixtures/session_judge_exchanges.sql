WITH said AS (
        SELECT *
          FROM (VALUES
                (1, 101, 'primary_first', 'tool_use', 'I''ll read the log first.', false),
                (1, 102, 'primary', 'end_turn', 'The disk was full.', false),
                (1, 103, 'monitor_sidecar', 'end_turn', 'All quiet.', false),
                (2, 104, 'primary', 'tool_use', 'Now the second file.', false),
                (3, 105, 'primary', 'end_turn', 'Pushed.', false),
                (3, 106, 'primary', 'end_turn', 'You stepped away. So far the disk was cleaned.', true),
                (4, 107, 'primary', 'end_turn', 'The check passed.', false),
                (5, 110, 'primary', 'end_turn', 'Both are done.', false),
                (5, 111, 'primary', NULL, 'And one mo', false),
                (6, 112, 'primary', 'tool_use', 'Looking.', false),
                (7, 113, 'primary', 'end_turn', 'Said after the decision.', false)
               ) AS s(turn, request, origin, stop, text, is_recap)
    ), session AS (
        INSERT INTO sessions.sessions (id, session_uuid, project_id, first_seen, last_seen)
        OVERRIDING SYSTEM VALUE
        VALUES (1, md5('session 1')::uuid, 1, '2026-12-01 10:00Z', '2026-12-01 11:41Z')
    ), turns AS (
        INSERT INTO memory.operator_turns
            (id, session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt,
             created_at, closed_at)
        OVERRIDING SYSTEM VALUE VALUES
            (1, 1, 1, 101, 102, 'operator', 'Why did it stop?', '2026-12-01 10:00Z', '2026-12-01 10:05Z'),
            (2, 1, 1, 104, 104, 'operator', 'Clean it up.', '2026-12-01 10:10Z', '2026-12-01 10:12Z'),
            (3, 1, 1, 105, 106, 'operator', 'And push.', '2026-12-01 10:12Z', '2026-12-01 10:20Z'),
            (4, 1, 1, 107, 107, 'machine', '<task-notification>', '2026-12-01 10:30Z', '2026-12-01 10:31Z'),
            (5, 1, 1, 110, 111, 'operator', 'Finish both.', '2026-12-01 10:35Z', '2026-12-01 10:39Z'),
            (6, 1, 1, 112, 112, 'operator', 'One more thing.', '2026-12-01 10:40Z', '2026-12-01 11:30Z'),
            (7, 1, 1, 113, 113, 'operator', 'Too late.', '2026-12-01 11:40Z', '2026-12-01 11:41Z')
    ), facts AS (
        INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
             prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
             interrupted, close_cause, ended_on, ended_on_version)
        SELECT id, 1, 'b', now(), id, kind, kind, 'pending', 'pending', 0, 0, false, false,
               'next_prompt', CASE WHEN id = 6 THEN 'question' ELSE 'other' END, 'v'
          FROM (VALUES (1, 'genuine'), (2, 'genuine'), (3, 'genuine'), (4, 'task-notification'),
                       (5, 'genuine'), (6, 'genuine'), (7, 'genuine')) AS k(id, kind)
    ), requests AS (
        INSERT INTO requests.requests
            (id, session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             operator_turn_id, created_at)
        OVERRIDING SYSTEM VALUE
        SELECT s.request, 1, 1, 1, '/v1/messages', true, 0, false, 1, '{}', '', '', 1, o.id, s.turn, now()
          FROM said s
          JOIN requests.turn_origins o ON o.code = s.origin
    ), responses AS (
        INSERT INTO responses.responses (request_id, response_status, stop_reason_id, completed_at)
        SELECT s.request, 200, w.id, now()
          FROM said s
          JOIN responses.stop_reasons w ON w.code = s.stop
    ), recaps AS (
        INSERT INTO prompt_kinds.classifications (request_id, session_id, kind_id, classifier_version)
        SELECT s.request, 1, k.id, 'v'
          FROM said s
          JOIN prompt_kinds.kinds k ON k.code = 'session-recap'
         WHERE s.is_recap
    )
INSERT INTO responses.stream_blocks
    (request_id, session_id, seq_ord, block_type_id, content, content_sha256, byte_size)
SELECT s.request, 1, 0, k.id, s.text, repeat('0', 64), length(s.text)
  FROM said s
  JOIN responses.stream_block_types k ON k.code = 'text'
