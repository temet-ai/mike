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
      JOIN sessions.sessions s ON s.id = t.session_id
      LEFT JOIN (memory.operator_turns n
                 JOIN memory.turn_facts nf ON nf.operator_turn_id = n.id AND nf.prompt_kind = 'genuine'
                 JOIN sessions.sessions ns ON ns.id = n.session_id
                  AND NOT sessions.is_driven_by_a_program(ns.launcher, ns.cwd))
        ON n.id = f.next_genuine_turn_id AND n.opened_by = 'operator' AND n.user_prompt ~* $3
     WHERE t.opened_by = 'operator' AND f.prompt_kind = 'genuine'
       AND NOT sessions.is_driven_by_a_program(s.launcher, s.cwd)
       AND (t.user_prompt ~* $2 OR n.id IS NOT NULL)
), anchored AS MATERIALIZED (
    SELECT s.correction_item_id, e.id AS item_id,
           CASE WHEN e.request_id IS NOT NULL THEN 'request' ELSE 'turn' END AS kind,
           coalesce(e.request_id, e.origin_turn_id)::text AS id
      FROM said s
      JOIN memory.semantic_items e
        ON e.id IN (SELECT (x ->> 'item_id')::bigint FROM jsonb_array_elements(s.top_anchors) AS x)
), origins_named AS MATERIALIZED (
    SELECT kind, id FROM anchored
    UNION
    SELECT 'turn', turn_id::text FROM said
    UNION
    SELECT 'turn', reply_turn_id::text FROM said WHERE reply_turn_id IS NOT NULL
    UNION
    SELECT 'turn_answer', corrected_turn_id::text FROM said
),
