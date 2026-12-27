WITH cited AS MATERIALIZED (
    SELECT * FROM decisions.session_observations
), agreed AS MATERIALIZED (
    SELECT item_id, min(note_id) AS note_id
      FROM cited
     GROUP BY item_id
    HAVING min(target) = max(target)
), candidates AS MATERIALIZED (
    SELECT o.point, o.variant, i.axis, i.item_key, coalesce(i.group_key, o.group_key) AS group_key,
           t.session_id,
           o.first_asked_at AS decided_at, c.available_at, c.target,
           coalesce(s.features -> i.question_key, '{}'::jsonb) AS features,
           i.question_key, historical.state,
           c.item_id, c.note_id, c.note_digest, c.turn_id, c.basis, c.citation_digest,
           coalesce(i.operator_turn_id, o.operator_turn_id) AS asked_turn,
           coalesce(i.request_id, o.request_id) AS asked_request
      FROM agreed a
      JOIN cited c USING (item_id, note_id)
      JOIN decisions.items i ON i.id = c.item_id
      JOIN decisions.opportunities o ON o.id = i.opportunity_id
      JOIN decisions.snapshots s ON s.opportunity_id = o.id
      JOIN memory.operator_turns t ON t.id = c.turn_id
      LEFT JOIN LATERAL (
          SELECT (array_agg(r.state))[1] AS state
            FROM decisions.attempts a
            JOIN decisions.records r ON r.id = coalesce(a.record_id, a.reused_record_id)
           WHERE o.point = 'lesson_supply' AND s.text_withdrawn_at IS NULL
             AND (o.origin = 'backfill' OR (o.variant = 'lesson_supply_v5' AND i.axis = 'situation_*'
                  AND NOT (s.features ? i.question_key)))
             AND a.opportunity_id = o.id AND a.role = 'active'
             AND r.point = o.point AND r.session_id = t.session_id
             AND r.questions ? i.question_key AND r.text_withdrawn_at IS NULL
             AND jsonb_typeof(r.state) = 'object' AND r.state <> '{}'
          HAVING count(DISTINCT r.state) = 1
      ) historical ON true
     WHERE s.text_withdrawn_at IS NULL AND ((jsonb_typeof(s.features -> i.question_key) = 'object'
             AND s.features -> i.question_key <> '{}') OR historical.state IS NOT NULL)
       AND NOT EXISTS (
           SELECT 1 FROM decisions.learning_reserved_groups reserved
            WHERE reserved.group_key IN (coalesce(i.group_key,o.group_key),decisions.learning_group(t.session_id))
       )
       AND c.available_at >= o.first_asked_at AND c.available_at <= now()
       AND NOT EXISTS (
           SELECT 1 FROM decisions.items other
           JOIN decisions.opportunities q ON q.id = other.opportunity_id
           WHERE other.item_key = i.item_key AND other.axis = i.axis AND other.id <> i.id
             AND q.point = o.point AND q.variant = o.variant AND q.origin = 'live'
             AND q.mode = 'on' AND q.eligibility = 'eligible' AND other.left_out_by IS NULL
       )
), stronger AS (
    SELECT c.point, c.variant, c.axis, c.item_key
      FROM candidates c
      JOIN decisions.evidence e ON e.point=c.point AND e.axis=c.axis AND e.item_key=c.item_key
     WHERE e.state='settled' AND NOT e.withdrawn AND NOT e.assisted
       AND e.writer IN ('operator','git','session','code')
       AND NOT EXISTS (SELECT 1 FROM decisions.evidence later WHERE later.supersedes_id=e.id)
    UNION ALL
    SELECT c.point, c.variant, c.axis, c.item_key
      FROM candidates c
      JOIN decisions.lesson_candidate_receipts r ON r.item_id=c.item_id
     WHERE r.applicable IS NOT NULL
    UNION ALL
    SELECT c.point, c.variant, c.axis, c.item_key
      FROM candidates c
      JOIN decisions.effects f ON f.item_id=c.item_id AND f.status='delivered'
      JOIN memory.supplied_items s ON s.decision_attempt=f.attempt_id
                                  AND f.receipt='supplied_item:' || s.id::text
      JOIN decisions.lesson_receipts r ON r.supplied_item_id=s.id
     WHERE c.point='lesson_supply' AND r.both_ways AND r.applicable IS NOT NULL
    UNION ALL
    SELECT e.point, e.variant, e.axis, e.item_key
      FROM decisions.learning_evidence e
     WHERE e.source <> $1 AND e.item_key IN (SELECT item_key FROM candidates)
)
SELECT c.question_key, c.state, c.point, c.variant, c.axis, c.item_key, c.group_key, c.session_id, c.decided_at,
       c.available_at, c.features, c.target, NULL::text AS incumbent,
       jsonb_build_object('origins', jsonb_build_array(
           jsonb_build_object('kind', 'session_note', 'id', c.note_id::text, 'digest', c.note_digest),
           jsonb_build_object('kind', CASE c.basis WHEN 'prompt' THEN 'turn' ELSE 'turn_answer' END,
                              'id', c.turn_id::text, 'digest', c.citation_digest))
           || CASE WHEN c.asked_turn IS NULL THEN '[]'::jsonb ELSE
                  jsonb_build_array(jsonb_build_object('kind','turn','id',c.asked_turn::text,'digest','here')) END
           || CASE WHEN c.asked_request IS NULL THEN '[]'::jsonb ELSE
                  jsonb_build_array(jsonb_build_object('kind','request','id',c.asked_request::text,'digest','here')) END
       ) AS ask, 'session' AS writer, $1 AS source, 1 AS source_version, 'item:' || c.item_id AS source_key
  FROM candidates c
 WHERE NOT EXISTS (SELECT 1 FROM stronger e WHERE (e.point,e.variant,e.axis,e.item_key)
                                            = (c.point,c.variant,c.axis,c.item_key))
 ORDER BY c.point, c.item_id
