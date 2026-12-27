WITH sessions AS (
        INSERT INTO sessions.sessions
            (id, session_uuid, project_id, first_seen, last_seen, kind, kind_rule, launcher)
        OVERRIDING SYSTEM VALUE
        SELECT n, md5('session ' || n)::uuid, 1, now() - interval '5 hours', now(), 'interactive',
               'entrypoint_cli', 'person'
          FROM generate_series(1, 8) AS n
    ), said AS (
        SELECT *
          FROM (VALUES
                (61, repeat('long ', 8000), 62),
                (62, 'perfect', NULL),
                (81, 'run the long check', NULL::bigint),
                (82, NULL, NULL),
                (21, 'fix the header', 22),
                (22, 'it doesn''t work', NULL),
                (31, 'write the migration', 32),
                (32, 'use the postgres container for this', 33),
                (33, 'I said use the postgres container', NULL),
                (41, 'fix the footer', 42),
                (42, 'merge it', NULL),
                (51, E'Fix the parser.\n\n## Out of scope\n\n- cleaning the importer queue retries', NULL)
               ) AS t(id, words, next_id)
    ), turns AS (
        INSERT INTO memory.operator_turns
            (id, session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt,
             tool_call_count, created_at, closed_at)
        OVERRIDING SYSTEM VALUE
        SELECT id, id / 10, 1, id * 100, id * 100, CASE WHEN id = 82 THEN 'machine' ELSE 'operator' END,
               words, CASE WHEN id = 82 THEN 2 END,
               now() - make_interval(mins => 300 - id % 10 * 60),
               now() - make_interval(mins => 270 - id % 10 * 60)
          FROM said
    ), facts AS (
        INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
             prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at,
             aborted, interrupted, close_cause, ended_on, ended_on_version, next_genuine_turn_id,
             stop_request_id)
        SELECT id, id / 10, 'v', now(), id * 100,
               CASE WHEN id = 82 THEN 'task-notification' ELSE 'genuine' END,
               CASE WHEN id = 82 THEN 'task-notification' ELSE 'genuine' END,
               'pending', 'pending', 0, 0, false, false, 'idle_reap', 'report', 'v', next_id,
               CASE WHEN id = 51 THEN 5200 ELSE id * 100 END
          FROM said
    ), requests AS (
        INSERT INTO requests.requests
            (id, session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             operator_turn_id, created_at, completed_at)
        OVERRIDING SYSTEM VALUE
        SELECT request, turn / 10, 1, 1, '/v1/messages', true, 1, false, 1, '{}', '', '', 1, 1, turn,
               now() - make_interval(mins => 299 - turn % 10 * 60),
               now() - make_interval(mins => 285 - turn % 10 * 60)
          FROM (SELECT id * 100, id FROM said UNION ALL SELECT 5200, 51) AS r(request, turn)
    ), answers AS (
        INSERT INTO responses.responses (request_id, response_status, stop_reason_id, completed_at)
        SELECT r.request, 200, w.id, now()
          FROM (VALUES (3100), (6100)) AS r(request)
          JOIN responses.stop_reasons w ON w.code = 'end_turn'
    ), answered AS (
        INSERT INTO responses.stream_blocks
            (request_id, session_id, block_type_id, seq_ord, content, content_sha256, byte_size)
        SELECT r.request, r.session, k.id, 0, 'It is written.', repeat('0', 64), 14
          FROM responses.stream_block_types k
         CROSS JOIN (VALUES (3100, 3), (6100, 6)) AS r(request, session)
         WHERE k.code = 'text'
    ), replies AS (
        INSERT INTO responses.stream_blocks
            (request_id, session_id, block_type_id, seq_ord, content, content_sha256, byte_size)
        SELECT r.request, 5, k.id, 0,
               'The parser works. Cleaning the importer queue retries is out of scope.', repeat('0', 64), 70
          FROM responses.stream_block_types k
         CROSS JOIN (VALUES (5100), (5200)) AS r(request)
         WHERE k.code = 'text'
    ), finding AS (
        INSERT INTO requests.diagnostics
            (request_id, category, analyzer, advice, matched_text, match_range)
        VALUES (5100, 'avoiding_work', 'scope', '', 'out of scope', '[57, 69]')
    ), cut AS (
        INSERT INTO requests.response_cuts (request_id, word, word_start, sentence)
        VALUES (5200, 'out of scope', 57, 'Cleaning the importer queue retries is out of scope.')
    ), uses AS (
        INSERT INTO tools.uses
            (id, wire_tool_use_id, request_id, ord, tool_name, session_id, input, file_path, created_at)
        OVERRIDING SYSTEM VALUE
        VALUES (4100, 'edit', 4100, 0, 'Edit', 4, '{"old_string": "a", "new_string": "b"}',
                '/work/app/footer.html', now() - interval '230 minutes'),
               (4200, 'merge', 4200, 0, 'Bash', 4, '{"command": "gh pr merge 5"}', NULL,
                now() - interval '170 minutes')
    ), results AS (
        INSERT INTO tools.results
            (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes,
             session_id, created_at)
        SELECT id, id, 0, false, '[]', repeat('0', 64), 2, 4, now() - interval '169 minutes'
          FROM (VALUES (4100), (4200)) AS u(id)
    ), opportunity AS (
        INSERT INTO decisions.opportunities
            (id, point, variant, subject_key, group_key, session_id, operator_turn_id, first_asked_at,
             known_until, eligibility)
        VALUES (md5('nudge')::uuid, 'prod_detect', 'prod_detect_v2', 'turn:31', 'session:3', 3, 31,
                now() - interval '170 minutes', now() - interval '170 minutes', 'eligible')
    ), snapshot AS (
        INSERT INTO decisions.snapshots (opportunity_id, state_hash, questions)
        VALUES (md5('nudge')::uuid, 'h', '{"only_nudge": {"type": "noul"}}')
    ), item AS (
        INSERT INTO decisions.items
            (id, opportunity_id, question_key, axis, item_key, position, target_type)
        OVERRIDING SYSTEM VALUE
        VALUES (1, md5('nudge')::uuid, 'only_nudge', 'only_nudge', 'turn:31', 0, 'yes_no')
    ), attempt AS (
        INSERT INTO decisions.attempts
            (id, opportunity_id, role, origin, outcome, answerer, answerer_revision, asked_at)
        VALUES (md5('attempt')::uuid, md5('nudge')::uuid, 'active', 'fresh', 'answered', 'm', 'm',
                now() - interval '170 minutes')
    ), effect AS (
        INSERT INTO decisions.effects
            (attempt_id, item_id, opportunity_id, consumer, action, effective, destination, status,
             decided_at)
        VALUES (md5('attempt')::uuid, 1, md5('nudge')::uuid, 'lesson_proposer', 'leave_out', 'true',
                'turn:31/leave_out', 'intended', now() - interval '170 minutes')
    )
INSERT INTO eval.import_batches (id, source_key, manifest, counts, imported_by)
OVERRIDING SYSTEM VALUE VALUES (1, 'a test', '{}', '{}', 'a test')
