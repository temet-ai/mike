WITH later AS MATERIALIZED (
        SELECT t.id, t.session_id, t.created_at, t.user_prompt
          FROM memory.operator_turns t
          JOIN memory.turn_facts f ON f.operator_turn_id = t.id
         WHERE t.created_at >= $1
           AND t.opened_by = 'operator'
           AND f.prompt_kind = 'genuine'
           AND char_length(t.user_prompt) <= 1500
           AND t.user_prompt ~* '\mi\M.{0,40}\m(said|say|told you|tell you|asked|ask you|asking|checking|saying|mentioned|meant|wanted)\M'
           AND NOT sessions.a_program_drives(t.session_id)
           AND NOT eval.is_excluded(t.session_id, t.id)
    )
SELECT l.id AS later_turn_id, l.created_at AS later_at, l.user_prompt AS later_message, l.session_id,
       m.id AS turn_id, m.created_at AS decided_at, m.user_prompt AS message, m.nth,
       p.id AS answered_turn_id, said.answer AS previous_reply,
       coalesce(m.user_prompt ~ '\[Image[ :#]', false) AS has_picture,
       p.stopped AS interrupted, p.checks_failed, p.tool_errors,
       decisions.learning_group(l.session_id) AS group_key
  FROM later l
 CROSS JOIN LATERAL (
       SELECT t.id, t.created_at, t.user_prompt, row_number() OVER (ORDER BY t.id DESC) AS nth
         FROM memory.operator_turns t
         JOIN memory.turn_facts f ON f.operator_turn_id = t.id
        WHERE t.session_id = l.session_id
          AND t.id < l.id
          AND t.opened_by = 'operator'
          AND f.prompt_kind = 'genuine'
        ORDER BY t.id DESC
        LIMIT 4) m
 CROSS JOIN LATERAL (
       SELECT t.id, f.interrupted OR f.aborted AS stopped, f.checks_failed,
              coalesce(t.tool_error_count, 0) AS tool_errors
         FROM memory.turn_facts f
         JOIN memory.operator_turns t ON t.id = f.operator_turn_id
        WHERE f.session_id = l.session_id
          AND f.next_genuine_turn_id = m.id
        ORDER BY t.id DESC
        LIMIT 1) p
  LEFT JOIN LATERAL memory.turn_answers(ARRAY[p.id]) said ON true
 WHERE NOT eval.is_excluded(l.session_id, m.id)
   AND NOT eval.is_excluded(l.session_id, p.id)
 ORDER BY l.id, m.nth
