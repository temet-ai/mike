WITH tagged AS (
    SELECT DISTINCT ON (a.correction_item_id)
           a.correction_item_id, a.corrected_turn_id, a.top_anchors, a.assigned_at
      FROM memory.pattern_assignments a
     WHERE a.assigned_at >= $1 AND a.top_anchors <> '[]'
     ORDER BY a.correction_item_id, a.assigned_at DESC
), said AS (
    SELECT g.*, i.text AS shown, i.request_id, i.session_id, t.id AS turn_id, t.user_prompt AS words,
           t.created_at AS said_at, n.id AS reply_turn_id, n.user_prompt AS reply, n.created_at AS replied_at
      FROM tagged g
      JOIN memory.semantic_items i ON i.id = g.correction_item_id
      JOIN memory.operator_turns t ON t.id = i.operator_turn_id
      JOIN memory.turn_facts f ON f.operator_turn_id = t.id
      LEFT JOIN memory.operator_turns n
        ON n.id = f.next_genuine_turn_id AND n.user_prompt ~* $3
       AND decisions.is_typed_by_the_operator(n.id)
     WHERE (t.user_prompt ~* $2 OR n.id IS NOT NULL)
       AND decisions.is_typed_by_the_operator(t.id)
)
SELECT s.correction_item_id AS item_id, s.corrected_turn_id, s.top_anchors AS anchors, s.shown,
       s.request_id, s.session_id, s.turn_id, s.words, s.said_at,
       s.reply_turn_id, s.reply, s.replied_at,
       coalesce(asked.decided_at, s.assigned_at) AS decided_at, asked.answer AS incumbent,
       cf.checks_count AS checks, cf.observed_after_change AS looked_after_change, cf.ended_on,
       cf.wait_backing, cf.aborted OR cf.interrupted AS stopped_by_hand,
       coalesce(c.tool_call_count, 0) AS tool_calls,
       coalesce(tools.used, '[]') AS used,
       jsonb_build_array(
           decisions.learning_origin('turn', s.turn_id::text),
           decisions.learning_origin('turn_answer', s.corrected_turn_id::text))
           || coalesce(examples.origins, '[]') AS origins,
       CASE WHEN s.reply_turn_id IS NOT NULL
            THEN decisions.learning_origin('turn', s.reply_turn_id::text) END AS reply_origin
  FROM said s
  JOIN memory.operator_turns c ON c.id = s.corrected_turn_id
  JOIN memory.turn_facts cf ON cf.operator_turn_id = c.id
  LEFT JOIN LATERAL (
        SELECT jsonb_agg(jsonb_build_object('tool', u.tool_name,
                                            'command', left(u.input ->> 'command', 2000),
                                            'path', coalesce(u.file_path, u.input ->> 'file_path',
                                                             u.input ->> 'notebook_path'),
                                            'failed', came.failed)
                         ORDER BY u.id) AS used
          FROM requests.requests r
          JOIN tools.uses u ON u.request_id = r.id
          LEFT JOIN LATERAL (
                SELECT bool_or(o.is_error) AS failed FROM tools.results o WHERE o.tool_use_id = u.id) came ON true
         WHERE r.operator_turn_id = c.id) tools ON true
  LEFT JOIN LATERAL (
        SELECT jsonb_agg(CASE WHEN e.request_id IS NOT NULL
                              THEN decisions.learning_origin('request', e.request_id::text)
                              ELSE decisions.learning_origin('turn', e.origin_turn_id::text) END) AS origins
          FROM memory.semantic_items e
         WHERE e.id IN (SELECT (x ->> 'item_id')::bigint FROM jsonb_array_elements(s.top_anchors) AS x)) examples ON true
  LEFT JOIN LATERAL (
        SELECT coalesce(d.effective #>> '{}', d.answer) AS answer, d.decided_at
          FROM decisions.decided_items d
         WHERE d.point = 'semantic_tag' AND d.variant = $4
           AND d.item_key = 'correction:' || s.correction_item_id
           AND d.eligibility = 'eligible' AND d.left_out_by IS NULL
         ORDER BY d.decided_at DESC
         LIMIT 1) asked ON true
 ORDER BY s.correction_item_id
