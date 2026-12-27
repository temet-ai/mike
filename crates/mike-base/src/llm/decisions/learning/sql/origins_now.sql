origin_numbers AS MATERIALIZED (
    SELECT k.kind, k.id, k.id::bigint AS number
      FROM origins_named k
     WHERE k.id ~ '^[0-9]{1,18}$'
), origin_requests AS MATERIALIZED (
    SELECT k.kind, k.id, r.operator_turn_id, r.session_id
      FROM (SELECT kind, id, number AS request_id FROM origin_numbers WHERE kind = 'request'
            UNION ALL
            SELECT n.kind, n.id, u.request_id
              FROM origin_numbers n
              JOIN tools.uses u ON u.id = n.number
             WHERE n.kind = 'tool_use') k
      JOIN requests.requests r ON r.id = k.request_id
), origin_sessions AS MATERIALIZED (
    SELECT s.id, s.session_uuid, s.kind,
           EXISTS (SELECT 1 FROM eval.population_exclusions x
                    WHERE x.session_id = s.id AND x.withdrawn_at IS NULL
                      AND x.operator_turn_id IS NULL) AS is_left_out,
           EXISTS (SELECT 1 FROM eval.population_exclusions x
                    WHERE x.session_id = s.id AND x.withdrawn_at IS NULL) AS is_partly_left_out
      FROM sessions.sessions s
), origin_turns AS MATERIALIZED (
    SELECT t.id, t.user_prompt, t.closed_at, t.start_request_id, s.kind AS session_kind
      FROM (SELECT number AS id FROM origin_numbers WHERE kind IN ('turn', 'turn_answer', 'judged_turn')
            UNION
            SELECT operator_turn_id FROM origin_requests
            UNION
            SELECT l.source_turn_id
              FROM origin_numbers n
              JOIN memory.lessons l ON l.id = n.number
             WHERE n.kind = 'lesson') wanted
      JOIN memory.operator_turns t ON t.id = wanted.id
      JOIN origin_sessions s ON s.id = t.session_id AND NOT s.is_left_out
     WHERE NOT EXISTS (SELECT 1 FROM eval.population_exclusions x
                        WHERE x.session_id = t.session_id AND x.withdrawn_at IS NULL
                          AND x.operator_turn_id = t.id)
), origin_answers AS MATERIALIZED (
    SELECT said.turn_id, said.answer
      FROM memory.turn_answers(ARRAY(
               SELECT DISTINCT n.number FROM origin_numbers n
                 JOIN origin_turns t ON t.id = n.number
                WHERE n.kind = 'turn_answer')) said
), origins_now AS MATERIALIZED (
    SELECT n.kind, n.id, decisions.learning_text_digest(coalesce(t.user_prompt, '')) AS digest
      FROM origin_numbers n
      JOIN origin_turns t ON t.id = n.number
     WHERE n.kind = 'turn'
    UNION ALL
    SELECT n.kind, n.id, decisions.learning_text_digest(coalesce(a.answer, ''))
      FROM origin_numbers n
      JOIN origin_turns t ON t.id = n.number
      LEFT JOIN origin_answers a ON a.turn_id = t.id
     WHERE n.kind = 'turn_answer'
    UNION ALL
    SELECT n.kind, n.id, 'here'
      FROM origin_numbers n
      JOIN origin_turns t ON t.id = n.number AND t.closed_at IS NOT NULL
                         AND t.session_kind IN ('interactive', 'stage', 'unknown')
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id AND f.prompt_kind IN ('genuine', 'launcher')
      JOIN requests.requests r ON r.id = t.start_request_id AND r.claude_code_agent_id IS NULL
     WHERE n.kind = 'judged_turn'
    UNION ALL
    SELECT n.kind, n.id, 'here'
      FROM origin_numbers n
      JOIN origin_sessions s ON s.id = n.number AND NOT s.is_left_out
     WHERE n.kind = 'session'
    UNION ALL
    SELECT r.kind, r.id, 'here'
      FROM origin_requests r
      LEFT JOIN origin_turns t ON t.id = r.operator_turn_id
      LEFT JOIN origin_sessions s ON s.id = r.session_id
     WHERE CASE WHEN r.operator_turn_id IS NOT NULL THEN t.id IS NOT NULL
                ELSE r.session_id IS NULL OR NOT s.is_partly_left_out END
    UNION ALL
    SELECT k.kind, k.id, decisions.learning_text_digest(m.body)
      FROM origins_named k
      JOIN mailbox.messages m
        ON m.message_uuid = CASE WHEN k.id ~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' THEN k.id::uuid END
      LEFT JOIN origin_sessions f ON f.id = m.from_session_id
      LEFT JOIN origin_sessions t ON t.id = m.to_session_id
     WHERE k.kind = 'message'
       AND (m.from_session_id IS NULL OR NOT f.is_left_out)
       AND (m.to_session_id IS NULL OR NOT t.is_left_out)
    UNION ALL
    SELECT k.kind, k.id, 'here'
      FROM origins_named k
      JOIN projects.projects p
        ON p.project_uuid = CASE WHEN k.id ~ '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' THEN k.id::uuid END
     WHERE k.kind = 'project'
    UNION ALL
    SELECT n.kind, n.id, decisions.learning_text_digest(l.text)
      FROM origin_numbers n
      JOIN memory.lessons l ON l.id = n.number
      LEFT JOIN origin_sessions s ON s.id = l.session_id
      LEFT JOIN origin_turns t ON t.id = l.source_turn_id
     WHERE n.kind = 'lesson'
       AND (l.session_id IS NULL OR NOT s.is_left_out)
       AND (l.source_turn_id IS NULL OR t.id IS NOT NULL)
    UNION ALL
    SELECT n.kind, n.id, decisions.learning_text_digest(concat_ws(E'\n', w.title, w.goal))
      FROM origin_numbers n
      JOIN work.threads w ON w.id = n.number
     WHERE n.kind = 'thread'
    UNION ALL
    SELECT n.kind, n.id, decisions.learning_text_digest(coalesce(e.data::text, ''))
      FROM origin_numbers n
      JOIN work.thread_log e ON e.id = n.number
      LEFT JOIN origin_sessions s ON s.session_uuid = e.session_uuid
     WHERE n.kind = 'thread_log'
       AND s.is_left_out IS NOT TRUE
    UNION ALL
    SELECT k.kind, k.id, decisions.learning_text_digest(
               concat_ws(E'\n', s.tldr, s.where_we_are, s.next_up, s.blockers, s.open_questions))
      FROM (SELECT kind, id, split_part(id, '@', 1)::bigint AS thread_id, split_part(id, '@', 2)::bigint AS at
              FROM origins_named
             WHERE kind = 'thread_state' AND id ~ '^[0-9]{1,18}@[0-9]{1,12}$') k
      JOIN work.thread_state s ON s.thread_id = k.thread_id
                              AND extract(epoch FROM s.updated_at)::bigint = k.at
    UNION ALL
    SELECT n.kind, n.id, decisions.learning_origin_now(n.kind, n.id)
      FROM origin_numbers n
     WHERE n.kind = 'blind_check'
    UNION ALL
    SELECT n.kind, n.id, decisions.session_note_digest(n.number)
      FROM origin_numbers n
     WHERE n.kind = 'session_note'
)
