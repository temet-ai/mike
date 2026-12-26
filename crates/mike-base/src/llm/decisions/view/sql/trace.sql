WITH asked AS (
    SELECT a.id AS attempt_id, o.id AS opportunity_id, o.point, o.variant
      FROM decisions.attempts a
      JOIN decisions.opportunities o ON o.id = a.opportunity_id
     WHERE a.record_id = $1
     LIMIT 1
),
answers AS (
    SELECT w.item_id,
           jsonb_agg(jsonb_build_object(
               'method', w.method, 'decides', w.decides, 'answer', w.answer,
               'probability', w.probability, 'artifact_id', w.artifact_id)
               ORDER BY w.decides DESC, w.method) AS answers
      FROM asked JOIN decisions.attempt_answers w USING (attempt_id)
     GROUP BY w.item_id
),
effects AS (
    SELECT e.item_id,
           jsonb_agg(jsonb_build_object(
               'consumer', e.consumer, 'action', e.action, 'effective', e.effective,
               'overridden_by', e.overridden_by, 'destination', nullif(e.destination, ''),
               'status', e.status, 'receipt', e.receipt, 'failure', e.failure,
               'delivered_at', e.delivered_at) ORDER BY e.id) AS uses
      FROM asked JOIN decisions.effects e USING (attempt_id)
     GROUP BY e.item_id
),
observed AS (
    SELECT i.id AS item_id, v.state, v.value, v.writer, v.source, v.source_key, v.observed_at AS at,
           v.detail, false AS proven
      FROM asked
      JOIN decisions.items i USING (opportunity_id)
      JOIN LATERAL (
           SELECT DISTINCT ON (e.source, e.source_key) e.*
             FROM decisions.evidence e
            WHERE e.point = asked.point
              AND (e.axis = i.axis AND e.item_key = i.item_key OR e.item_id = i.id)
              AND e.source <> $2
            ORDER BY e.source, e.source_key, e.source_version DESC, e.observation DESC) v
           ON NOT v.withdrawn
    UNION ALL
    SELECT i.id, 'settled', x.target, x.writer, x.source, x.source_key, x.available_at,
           '{}'::jsonb, true
      FROM asked
      JOIN decisions.items i USING (opportunity_id)
      JOIN LATERAL (
           SELECT e.target, e.writer, e.source, e.source_key, e.available_at
             FROM decisions.learning_evidence e
            WHERE e.point = asked.point AND e.variant = asked.variant AND e.axis = i.axis
              AND e.item_key = i.item_key
           OFFSET 0) x ON true
),
later AS (
    SELECT item_id,
           jsonb_agg(jsonb_build_object(
               'state', state, 'value', value, 'writer', writer, 'source', source,
               'source_key', source_key, 'at', at, 'detail', detail, 'proven', proven)
               ORDER BY at, proven DESC, source) AS later
      FROM (SELECT DISTINCT ON (item_id, source, source_key) *
              FROM observed ORDER BY item_id, source, source_key, proven DESC) once
     GROUP BY item_id
),
items AS (
    SELECT jsonb_agg(jsonb_build_object(
               'question_key', i.question_key, 'item', i.item_key, 'left_out_by', i.left_out_by,
               'score', i.score, 'answers', coalesce(w.answers, '[]'::jsonb),
               'uses', coalesce(e.uses, '[]'::jsonb), 'later', coalesce(l.later, '[]'::jsonb))
               ORDER BY i.left_out_by IS NOT NULL, i.position, i.id) AS items
      FROM asked
      JOIN decisions.items i USING (opportunity_id)
      LEFT JOIN answers w ON w.item_id = i.id
      LEFT JOIN effects e ON e.item_id = i.id
      LEFT JOIN later l ON l.item_id = i.id
)
SELECT jsonb_build_object(
           'missing', to_jsonb(coalesce(n.missing, '{}')), 'cut', to_jsonb(coalesce(n.cut, '{}')),
           'sources', coalesce(n.sources, '[]'::jsonb), 'items', coalesce(i.items, '[]'::jsonb),
           'uses_of_the_call', coalesce(c.uses, '[]'::jsonb))
  FROM asked
  LEFT JOIN decisions.snapshots n ON n.opportunity_id = asked.opportunity_id
  LEFT JOIN items i ON true
  LEFT JOIN effects c ON c.item_id IS NULL
