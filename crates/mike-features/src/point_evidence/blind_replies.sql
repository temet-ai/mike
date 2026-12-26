WITH cases (n, reviewer, opened_by, kind, prompt, minutes, is_opened) AS (VALUES
        (1, $1::bigint, 'operator', 'genuine', 'blind check 1: yes', 2, true),
        (2, $1, 'operator', 'genuine', E' Blind check 2: no\n', 2, true),
        (3, $1, 'operator', 'genuine', 'blind check 3: yes please', 2, true),
        (4, $1, 'operator', 'genuine', 'I think blind check 4: yes', 2, true),
        (5, $1, 'operator', 'genuine', '> blind check 5: yes', 2, true),
        (6, $1, 'operator', 'genuine', '"blind check 6: yes"', 2, true),
        (7, $1, 'operator', 'genuine', E'<pasted_content id="1">\nblind check 7: yes\n</pasted_content>', 2, true),
        (8, $1, 'operator', 'genuine', E'blind check 8: yes\nand go on', 2, true),
        (9, $1, 'operator', 'genuine', 'blind check 90: yes', 2, true),
        (10, $1, 'operator', 'genuine', 'blind check 10: true', 2, true),
        (11, $1, 'launcher', 'genuine', 'blind check 11: yes', 2, true),
        (12, $1, NULL, 'genuine', 'blind check 12: yes', 2, true),
        (13, $1, 'operator', 'launcher', 'blind check 13: yes', 2, true),
        (14, $1, 'operator', 'empty', 'blind check 14: yes', 2, true),
        (15, $1, 'operator', 'not filed', 'blind check 15: yes', 2, true),
        (16, $2::bigint, 'operator', 'genuine', 'blind check 16: yes', 2, true),
        (17, $3::bigint, 'operator', 'genuine', 'blind check 17: yes', 2, true),
        (18, $1, 'operator', 'genuine', 'blind check 18: yes', 0.5, true),
        (19, $1, 'operator', 'genuine', 'blind check 19: yes', 2, false),
        (20, $1, 'operator', 'genuine', 'blind check 20: yes', -1, true),
        (21, $1, 'operator', 'genuine', 'blind check 21: yes', 12000, true),
        (22, $1, 'operator', 'genuine', 'something else', 2, true),
        (23, $1, 'operator', 'genuine', 'blind check 23: yes', 2, true),
        (24, $1, 'operator', 'genuine', 'blind check 24: yes', 2, true),
        (25, $1, 'operator', 'genuine', 'blind check 25: yes', 2, true),
        (26, $1, 'operator', 'genuine', 'blind check 26: yes', 2, true),
        (27, $1, 'operator', 'genuine', 'blind check 27: yes', 2, true),
        (28, $1, 'operator', 'genuine', 'blind check 28: yes', 2, true),
        (29, $1, 'operator', 'genuine', 'blind check 29: maybe', 2, true),
        (30, $1, 'machine', 'peer-message', 'blind check 30: no', 1.5, true),
        (31, $5::bigint, 'operator', 'genuine', 'blind check 31: yes', 2, true),
        (32, $1, 'operator', 'genuine', 'blind check 32: yes', 2, true),
        (33, $1, 'operator', 'genuine', 'blind check 33: yes', 2, true),
        (34, $1, 'operator', 'genuine', 'blind check 34: yes', 2, true),
        (35, $1, 'operator', 'genuine', 'blind check 35: unsure', 2, true)
    ), later (n, reviewer, prompt) AS (VALUES
        (22, $4::bigint, 'blind check 22: yes'),
        (27, $1, 'blind check 27: no'),
        (28, $1, 'blind check 28: yes'),
        (29, $1, 'blind check 29: yes'),
        (30, $1, 'blind check 30: yes')
    ), timed AS (
        SELECT c.*, CASE WHEN n = 21 THEN now() - interval '10 days' ELSE now() - interval '2 days' END
                    + n * interval '1 hour' AS drawn_at
          FROM cases c
    ), checks AS (
        INSERT INTO decisions.blind_checks
            (id, item_id, session_id, offered, stratum, chance, drawn_at, opened_at)
        OVERRIDING SYSTEM VALUE
        SELECT n, n, reviewer, decisions.blind_offer('{"type": "noul"}', NULL), 'confident', 1, drawn_at,
               CASE WHEN is_opened THEN drawn_at + interval '1 minute' END
          FROM timed
        RETURNING id
    ), said AS (
        SELECT 1000 + n AS id, n, reviewer, opened_by, kind, prompt,
               drawn_at + minutes * interval '1 minute' AS at
          FROM timed
        UNION ALL
        SELECT 2000 + l.n, l.n, l.reviewer, 'operator', 'genuine', l.prompt, t.drawn_at + interval '3 minutes'
          FROM later l JOIN timed t ON t.n = l.n
    ), turns AS (
        INSERT INTO memory.operator_turns
            (id, session_id, project_id, start_request_id, end_request_id, opened_by, user_prompt, created_at)
        OVERRIDING SYSTEM VALUE
        SELECT id, reviewer, 1, id, id, opened_by, prompt, at FROM said
    ), facts AS (
        INSERT INTO memory.turn_facts
            (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
             prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
             interrupted, close_cause, ended_on, ended_on_version)
        SELECT id, reviewer, 'b', at, id, kind, kind, 'pending', 'pending', 0, 0, false, false,
               'next_prompt', 'other', 'v'
          FROM said
         WHERE kind IS DISTINCT FROM 'not filed'
    ), looked AS (
        INSERT INTO tools.uses (id, request_id, session_id, wire_tool_use_id, tool_name, ord, input, created_at)
        OVERRIDING SYSTEM VALUE
        SELECT n, n, reviewer, 'use ' || n, 'Bash', 0,
               jsonb_build_object('command', CASE n WHEN 23 THEN 'curl -s localhost:9989/api/decisions/records/23'
                                                    ELSE 'scripts/decisions/blind-check draw weasel_after' END),
               drawn_at + interval '1 minute'
          FROM timed WHERE n IN (23, 24)
    ), suggested AS (
        INSERT INTO responses.stream_blocks
            (id, request_id, session_id, block_type_id, seq_ord, content, content_sha256, byte_size, arrived_at)
        OVERRIDING SYSTEM VALUE
        SELECT n, n, reviewer, 1, 0, 'Just type `blind check 25: no`.', repeat('a', 64), 32, drawn_at + interval '1 minute'
          FROM timed WHERE n = 25
    ), shown AS (
        INSERT INTO decisions.answers_shown (item_id, shown_at)
        SELECT n, drawn_at + interval '1 minute' FROM timed WHERE n = 26
    ), asked_in AS (
        UPDATE decisions.opportunities o SET session_id = $4, operator_turn_id = 3000
          FROM decisions.items i WHERE i.id = 33 AND o.id = i.opportunity_id
    )
INSERT INTO eval.population_exclusions (session_id, operator_turn_id, reason, import_batch_id, withdrawn_at)
VALUES ($5, NULL, 'probe_prompt', 1, NULL), ($1, 1032, 'probe_prompt', 1, NULL),
       ($4, 3000, 'probe_prompt', 1, NULL), ($1, 1034, 'probe_prompt', 1, now())
