WITH latest AS (
        SELECT DISTINCT ON (l.operator_turn_id) l.id, l.operator_turn_id, l.session_id, l.label,
               l.action, l.created_at, l.provenance -> 'review' ->> 'blind' = 'true' AS is_blind
          FROM eval.labels l
         WHERE l.source = 'spa'
           AND l.subject_kind = 'turn'
           AND l.axis = 'reaction'
           AND l.created_at >= $1
         ORDER BY l.operator_turn_id, l.id DESC
    )
SELECT l.id AS label_id, l.operator_turn_id AS turn_id, l.session_id, l.label, l.created_at AS set_at,
       COALESCE(t.user_prompt, '') AS user_prompt,
       said.answer AS closing_reply,
       COALESCE(n.user_prompt, '') AS next_prompt,
       COALESCE(n.created_at, t.closed_at, t.created_at) AS decided_at,
       decisions.learning_group(l.session_id) AS group_key,
       jsonb_build_array(decisions.learning_origin('turn', t.id::text),
                         decisions.learning_origin('turn_answer', t.id::text))
           || CASE WHEN n.id IS NULL THEN '[]'
                   ELSE jsonb_build_array(decisions.learning_origin('turn', n.id::text)) END AS origins
  FROM latest l
  JOIN memory.operator_turns t ON t.id = l.operator_turn_id
  LEFT JOIN memory.turn_answers(ARRAY(SELECT operator_turn_id FROM latest)) said ON said.turn_id = t.id
  LEFT JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  LEFT JOIN memory.operator_turns n ON n.id = f.next_genuine_turn_id
 WHERE l.action = 'assert'
   AND NOT eval.is_excluded(l.session_id, l.operator_turn_id)
   AND NOT eval.is_excluded(l.session_id, n.id)
   AND l.is_blind
 ORDER BY l.id
