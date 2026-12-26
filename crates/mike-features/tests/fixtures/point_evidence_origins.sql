WITH sessions AS (
        INSERT INTO sessions.sessions
            (id, session_uuid, project_id, first_seen, last_seen, kind, kind_rule, launcher)
        OVERRIDING SYSTEM VALUE
        SELECT n, md5('session ' || n)::uuid, 1, now() - interval '5 hours', now(), 'interactive',
               CASE WHEN n = 1 THEN 'entrypoint_cli' ELSE 'entrypoint_sdk' END, 'person'
          FROM generate_series(1, 4) AS n
    ), turns AS (
        INSERT INTO memory.operator_turns
            (id, session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt,
             created_at, closed_at)
        OVERRIDING SYSTEM VALUE
        SELECT id, id / 10, 1, id * 100, id * 100, 'operator', words,
               now() - make_interval(mins => 300 - id % 10 * 60),
               now() - make_interval(mins => 270 - id % 10 * 60)
          FROM (VALUES (11, 'continue'),
                       (21, 'fix the build'), (22, 'that is an excuse again'),
                       (31, 'Then push when green.'), (32, 'I told you not to push.'),
                       (41, 'work on #718'), (42, 'and the rest')) AS t(id, words)
    ), facts AS (
        INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
             prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at,
             aborted, interrupted, close_cause, ended_on, ended_on_version, next_genuine_turn_id)
        SELECT id, id / 10, 'v', now(), id * 100, 'genuine', 'genuine', 'pending', 'pending', 0, 0,
               false, false, 'next_prompt', 'report', 'v', CASE WHEN id = 21 THEN 22 END
          FROM (VALUES (11), (21), (22), (31), (32), (41), (42)) AS t(id)
    ), replied AS (
        INSERT INTO requests.requests
            (id, session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop,
             status_id, params, last_user_message, human_prompt, turn_type_id, turn_origin_id,
             operator_turn_id, created_at, completed_at)
        OVERRIDING SYSTEM VALUE
        SELECT turn * 100, turn / 10, 1, 1, '/v1/messages', true, 1, false, 1, '{}', '', '', 1, 1, turn,
               now() - interval '240 minutes', now() - interval '210 minutes'
          FROM (VALUES (21), (31), (42)) AS t(turn)
    ), reply AS (
        INSERT INTO responses.stream_blocks
            (request_id, session_id, block_type_id, seq_ord, content, content_sha256, byte_size)
        SELECT 2100, 2, id, 0, 'I left it. The failure is pre-existing.',
               repeat('0', 64), 39
          FROM responses.stream_block_types WHERE code = 'text'
    ), finding AS (
        INSERT INTO requests.diagnostics
            (request_id, category, analyzer, advice, matched_text, match_range)
        VALUES (2100, 'deflecting_blame', 'blame', '', 'pre-existing', '[26, 38]')
    ), judged AS (
        INSERT INTO decisions.records
            (id, point, mode, question_set, question_set_hash, model_requested, state, questions,
             request_body, outcome, answers, session_id, created_at)
        VALUES (4000, 'session_judge', 'on', 'v', 'h', 'm', '{"first_ask": "work on #718"}', '{}',
                '{}', 'ok', '{}', 4, now() - interval '100 minutes')
    ), commits AS (
        INSERT INTO workspace.change_events
            (project_id, session_id, checkout, at, kind, paths, subject, detail)
        SELECT 1, session, '/work/app', now() - interval '80 minutes', 'commit', '{}', 'a change',
               '{"author": "shell", "branch": "fix-718"}'
          FROM (VALUES (1), (4)) AS c(session)
    ), merge AS (
        INSERT INTO tools.uses
            (id, wire_tool_use_id, request_id, ord, tool_name, session_id, input, created_at)
        OVERRIDING SYSTEM VALUE
        VALUES (4200, 'merge', 4200, 0, 'Bash', 4, '{"command": "gh pr merge 5"}',
                now() - interval '70 minutes')
    ), merged AS (
        INSERT INTO tools.results
            (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes,
             session_id, created_at)
        VALUES (4200, 4200, 0, false, '[]', repeat('0', 64), 2, 4, now() - interval '69 minutes')
    )
INSERT INTO eval.import_batches (id, source_key, manifest, counts, imported_by)
OVERRIDING SYSTEM VALUE VALUES (1, 'a test', '{}', '{}', 'a test')
