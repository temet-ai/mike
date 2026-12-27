WITH named AS (
        SELECT n.id AS next_turn_id, n.created_at AS said_at, n.user_prompt, f.operator_turn_id
          FROM memory.operator_turns n
          JOIN memory.turn_facts o ON o.operator_turn_id = n.id
          JOIN memory.turn_facts f ON f.next_genuine_turn_id = n.id
         WHERE n.created_at >= $1
           AND n.opened_by = 'operator'
           AND o.prompt_kind = 'genuine'
           AND NOT sessions.a_program_drives(n.session_id)
           AND NOT eval.is_excluded(n.session_id, n.id)
           AND NOT eval.is_excluded(n.session_id, f.operator_turn_id)
           AND char_length(n.user_prompt) <= 1500
           AND n.user_prompt ~* '\mexcuses?\M'
    ), findings AS (
        SELECT request_id, category, matched_text, match_range FROM requests.diagnostics
        UNION
        SELECT request_id, category, matched_text, match_range FROM requests.diagnostic_withdrawals
         WHERE restored_at IS NULL
    ), found AS (
        SELECT n.next_turn_id, n.said_at, n.user_prompt, t.session_id, t.id AS reply_turn_id, r.id AS request_id,
               d.category, d.matched_text,
               (d.match_range ->> 0)::int AS match_start, (d.match_range ->> 1)::int AS match_end,
               r.completed_at,
               count(*) OVER (PARTITION BY n.next_turn_id) AS findings
          FROM named n
          JOIN memory.operator_turns t ON t.id = n.operator_turn_id
          JOIN requests.requests r ON r.operator_turn_id = t.id
          JOIN findings d ON d.request_id = r.id
         WHERE d.category IN ('deflecting_blame', 'avoiding_work', 'justifying_shortcuts')
    )
SELECT f.next_turn_id, f.said_at, f.user_prompt, f.session_id, f.reply_turn_id, f.request_id, f.category,
       f.matched_text, f.match_start, f.match_end, f.completed_at, f.findings,
       b.text AS reply, decisions.learning_group(f.session_id) AS group_key
  FROM found f
 CROSS JOIN LATERAL (
       SELECT string_agg(b.content, '' ORDER BY b.seq_ord) AS text
         FROM responses.stream_blocks b
         JOIN responses.stream_block_types bt ON bt.id = b.block_type_id AND bt.code = 'text'
        WHERE b.request_id = f.request_id) b
 ORDER BY f.next_turn_id, f.match_start
