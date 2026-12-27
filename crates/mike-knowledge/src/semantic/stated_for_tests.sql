BEGIN;
SET LOCAL session_replication_role = replica;
INSERT INTO requests.requests
       (id, session_id, project_id, method_id, path, is_streaming, message_count, is_tool_loop, status_id,
        params, last_user_message, human_prompt, turn_type_id, turn_origin_id, operator_turn_id, created_at)
OVERRIDING SYSTEM VALUE
SELECT n, s.id, s.project_id, 1, '/v1/messages', false, 0, false, 3, '{}', '', '', 1, 1,
       CASE WHEN n < 95 THEN n END, now() - interval '1 hour'
  FROM generate_series(91, 99) n
 CROSS JOIN (SELECT id, project_id FROM sessions.sessions ORDER BY id LIMIT 1) s;
INSERT INTO memory.operator_turns
       (id, session_id, project_id, start_request_id, end_request_id, created_at, opened_by, user_prompt,
        final_assistant_text, tool_call_count)
OVERRIDING SYSTEM VALUE
SELECT t.id, s.id, s.project_id, t.id, t.id, now() - interval '1 hour', 'operator', t.words, 'It is done.', t.calls
  FROM (VALUES (91, 'change the parser', 1), (92, 'You never tested it.', 0),
               (93, 'that is the wrong file', 0), (94, 'Sorry, my mistake.', 0)) AS t (id, words, calls)
 CROSS JOIN (SELECT id, project_id FROM sessions.sessions ORDER BY id LIMIT 1) s;
INSERT INTO memory.turn_facts
       (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
        prompt_kind_at_close, next_state, next_state_at_close, next_genuine_turn_id,
        next_genuine_request_id, text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on, ended_on_version, wait_backing)
SELECT t.id, t.session_id, 'test', now(), t.id, 'genuine', 'genuine',
       CASE WHEN t.id < 94 THEN 'resolved' ELSE 'pending' END, 'pending',
       CASE WHEN t.id < 94 THEN t.id + 1 END, CASE WHEN t.id < 94 THEN t.id + 1 END, 0, 0, false, false, 'next_prompt', 'report', 'test', 'none'
  FROM memory.operator_turns t;
INSERT INTO tools.uses (id, wire_tool_use_id, request_id, ord, tool_name, input, file_path, session_id)
OVERRIDING SYSTEM VALUE
SELECT 95, 'use-95', r.id, 0, 'Edit', '{"file_path": "/r/parser.rs"}', '/r/parser.rs', r.session_id
  FROM requests.requests r
 WHERE r.id = 91;
INSERT INTO tools.results (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes, session_id)
SELECT u.request_id, u.id, 0, false, '"ok"', '\x00', 2, u.session_id
  FROM tools.uses u
 WHERE u.id = 95;
INSERT INTO memory.semantic_items
       (id, kind, session_id, operator_turn_id, request_id, origin_session_uuid, origin_turn_id, source_ref,
        pattern, text, text_chars, embedding, embedder_key, vector_source, builder_version, effective_at, data)
OVERRIDING SYSTEM VALUE
SELECT i.id, i.kind, t.session_id, i.turn_id, i.request_id,
       CASE WHEN i.kind = 'anchor' THEN gen_random_uuid() END, CASE WHEN i.kind = 'anchor' THEN 1 END,
       CASE WHEN i.kind = 'anchor' THEN 'mirror:p:' || i.id ELSE 'memory.operator_turns:' || i.turn_id END,
       i.pattern, i.words, length(i.words), array_fill(1::real, ARRAY[768])::vector, 'k', 'embedded', 'test',
       now(), '{"text_source": "request"}'
  FROM (VALUES (101, 'turn_prompt', 92, 92, NULL, 'You never tested it.'),
               (102, 'turn_prompt', 93, 93, NULL, 'that is the wrong file'),
               (103, 'anchor', NULL, 98, 'claimed-done-without-checking', 'no test was run'),
               (104, 'anchor', NULL, 99, 'work-not-landed', 'where is the merge')
       ) AS i (id, kind, turn_id, request_id, pattern, words)
  LEFT JOIN memory.operator_turns t ON t.id = i.turn_id;
INSERT INTO memory.pattern_assignments
       (corrected_turn_id, correction_item_id, qualification, qualification_ref, pattern, score, similarity,
        top_anchors, floor_id, tagger_version, embedder_key, assigned_at)
SELECT a.corrected, a.item, 'live_verdict', 'memory.turn_verdicts:' || a.item, 'work-not-landed', 0.1, 0.7,
       '[{"item_id": 104, "pattern": "work-not-landed", "origin_session_uuid": null, "request_id": 99,
          "similarity": 0.7, "score": 0.1},
         {"item_id": 103, "pattern": "claimed-done-without-checking", "origin_session_uuid": null,
          "request_id": 98, "similarity": 0.6, "score": 0.05}]',
       1, 'test', 'k', now()
  FROM (VALUES (91, 101), (92, 102)) AS a (corrected, item);
COMMIT;
