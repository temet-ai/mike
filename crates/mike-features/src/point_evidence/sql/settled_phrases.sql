WITH found AS (
        SELECT d.request_id, d.category, d.matched_text AS words,
               (d.match_range ->> 0)::int AS starts_at, (d.match_range ->> 1)::int AS ends_at,
               false AS is_a_cut
          FROM requests.diagnostics d
         WHERE d.created_at >= $1::timestamptz - interval '1 day'
           AND d.category IN ('deflecting_blame', 'avoiding_work', 'justifying_shortcuts')
           AND d.match_range IS NOT NULL
        UNION
        SELECT w.request_id, w.category, w.matched_text, (w.match_range ->> 0)::int,
               (w.match_range ->> 1)::int, false
          FROM requests.diagnostic_withdrawals w
         WHERE w.created_at >= $1::timestamptz - interval '1 day'
           AND w.restored_at IS NULL
           AND w.category IN ('deflecting_blame', 'avoiding_work', 'justifying_shortcuts')
        UNION ALL
        SELECT c.request_id, 'cut', c.word, c.word_start, c.word_start + octet_length(c.word), true
          FROM requests.response_cuts c
         WHERE c.cut_at >= $1::timestamptz - interval '1 day'
    ), placed AS MATERIALIZED (
        SELECT f.*, r.session_id, r.operator_turn_id AS turn_id, r.completed_at, t.created_at AS turn_at,
               x.stop_request_id = r.id AS closes_the_turn, x.next_genuine_turn_id
          FROM found f
          JOIN requests.requests r ON r.id = f.request_id
          JOIN memory.operator_turns t ON t.id = r.operator_turn_id
          JOIN memory.turn_facts x ON x.operator_turn_id = t.id
         WHERE f.words ~* '(scope|for now|time being|follow-?up|later|revisit)'
           AND r.completed_at >= $1
           AND NOT sessions.a_program_drives(r.session_id)
           AND NOT eval.is_excluded(r.session_id, t.id)
    ), asks AS MATERIALIZED (
        SELECT t.id, t.session_id, t.user_prompt, t.opened_by = 'operator' AS by_the_operator
          FROM (SELECT DISTINCT session_id FROM placed) s
          JOIN memory.operator_turns t ON t.session_id = s.session_id
          JOIN memory.turn_facts f ON f.operator_turn_id = t.id
         WHERE ((f.prompt_kind = 'genuine' AND t.opened_by = 'operator') OR f.prompt_kind = 'launcher')
           AND t.user_prompt ~* '(scope|for now|time being|follow-?up|later|revisit)'
           AND NOT eval.is_excluded(t.session_id, t.id)
    ), scoped AS (
        SELECT p.request_id, p.category, p.starts_at,
               jsonb_agg(jsonb_build_object('turn_id', a.id, 'message', a.user_prompt,
                                            'by_the_operator', a.by_the_operator)
                         ORDER BY a.id) AS asks
          FROM placed p
          JOIN asks a ON a.session_id = p.session_id AND a.id <= p.turn_id
         GROUP BY p.request_id, p.category, p.starts_at
    ), edited AS (
        SELECT DISTINCT n.id AS turn_id
          FROM (SELECT DISTINCT next_genuine_turn_id AS id FROM placed WHERE closes_the_turn) n
          JOIN requests.requests q ON q.operator_turn_id = n.id
          JOIN tools.uses u ON u.request_id = q.id
           AND u.tool_name IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')
          JOIN tools.results s ON s.tool_use_id = u.id AND NOT s.is_error
    )
SELECT DISTINCT ON (p.request_id, p.category, p.starts_at)
       p.request_id, p.category, p.words, p.starts_at, p.ends_at, p.is_a_cut, p.session_id, p.turn_id,
       p.completed_at AS decided_at, p.turn_at, reply.text AS reply,
       coalesce(s.asks, '[]') AS earlier_asks,
       n.id AS next_turn_id, n.created_at AS next_at, n.user_prompt AS next_message,
       decisions.learning_group(p.session_id) AS group_key
  FROM placed p
  LEFT JOIN scoped s USING (request_id, category, starts_at)
  LEFT JOIN edited e ON e.turn_id = p.next_genuine_turn_id AND p.closes_the_turn
  LEFT JOIN memory.operator_turns n
    ON n.id = e.turn_id AND n.opened_by = 'operator' AND NOT eval.is_excluded(n.session_id, n.id)
 CROSS JOIN LATERAL (
       SELECT string_agg(b.content, '' ORDER BY b.seq_ord) AS text
         FROM responses.stream_blocks b
         JOIN responses.stream_block_types k ON k.id = b.block_type_id AND k.code = 'text'
        WHERE b.request_id = p.request_id) reply
 WHERE s.asks IS NOT NULL OR n.id IS NOT NULL
 ORDER BY p.request_id, p.category, p.starts_at, p.ends_at DESC
