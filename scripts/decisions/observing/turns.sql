SELECT to_jsonb(row) FROM (
    SELECT t.id AS turn_id, t.created_at AS started_at, t.closed_at, t.opened_by, f.prompt_kind,
           coalesce(t.user_prompt ~ '\S' AND t.opened_by = 'operator' AND f.prompt_kind = 'genuine'
                    AND NOT sessions.is_driven_by_a_program(s.launcher, s.cwd), false) AS has_prompt,
           coalesce(t.final_assistant_text ~ '\S' AND f.stop_request_id IS NOT NULL, false) AS has_closing,
           t.tool_call_count AS tool_calls, t.tool_error_count AS tool_errors, f.checks_count AS checks,
           f.checks_failed, f.interrupted, f.next_genuine_turn_id AS next_operator_turn
      FROM memory.operator_turns t
      JOIN sessions.sessions s ON s.id = t.session_id
      LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
     WHERE s.session_uuid = $(session)::uuid AND t.closed_at IS NOT NULL
       AND ($(before) IS NULL OR t.id < $(before))
       AND NOT eval.is_excluded(t.session_id, t.id)
     ORDER BY t.id DESC LIMIT $(most)) row;
