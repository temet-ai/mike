, origins AS MATERIALIZED (
    SELECT o.kind, o.id, jsonb_build_object('kind', o.kind, 'id', o.id, 'digest', now.digest) AS origin
      FROM origins_named o
      LEFT JOIN origins_now now ON now.kind = o.kind AND now.id = o.id
), examples AS (
    SELECT a.correction_item_id, jsonb_agg(o.origin ORDER BY a.item_id) AS origins
      FROM anchored a
      JOIN origins o ON o.kind = a.kind AND coalesce(o.id, '') = coalesce(a.id, '')
     GROUP BY a.correction_item_id
)
SELECT s.correction_item_id AS item_id, s.corrected_turn_id, s.top_anchors AS anchors, s.shown,
       s.request_id, s.session_id, s.turn_id, s.words, s.said_at,
       s.reply_turn_id, s.reply, s.replied_at,
       coalesce(asked.decided_at, s.assigned_at) AS decided_at, asked.answer AS incumbent,
       cf.checks_count AS checks, cf.observed_after_change AS looked_after_change, cf.ended_on,
       cf.wait_backing, cf.aborted OR cf.interrupted AS stopped_by_hand,
       coalesce(c.tool_call_count, 0) AS tool_calls,
       coalesce(tools.used, '[]') AS used,
       jsonb_build_array(asked_in.origin, answered.origin)
           || coalesce(examples.origins, '[]') AS origins,
       replied.origin AS reply_origin
  FROM said s
  JOIN memory.operator_turns c ON c.id = s.corrected_turn_id
  JOIN memory.turn_facts cf ON cf.operator_turn_id = c.id
  -- Join on the whole reference. Filtering by kind alone made the planner
  -- scan all turn origins again for each correction. IDs here are bigint text.
  JOIN origins asked_in ON asked_in.kind || ':' || asked_in.id = 'turn:' || s.turn_id
  JOIN origins answered ON answered.kind || ':' || answered.id = 'turn_answer:' || s.corrected_turn_id
  LEFT JOIN origins replied ON replied.kind || ':' || replied.id = 'turn:' || s.reply_turn_id
  LEFT JOIN examples ON examples.correction_item_id = s.correction_item_id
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
        SELECT coalesce(d.effective #>> '{}', d.answer) AS answer, d.decided_at
          FROM decisions.decided_items d
         WHERE d.point = 'semantic_tag' AND d.variant = $4
           AND d.item_key = 'correction:' || s.correction_item_id
           AND d.eligibility = 'eligible' AND d.left_out_by IS NULL
         ORDER BY d.decided_at DESC
         LIMIT 1) asked ON true
 ORDER BY s.correction_item_id
