WITH proven AS (
    SELECT r.*, s.supplied_at, s.lesson_id, s.chance, s.decision_attempt
      FROM decisions.lesson_receipts r
      JOIN memory.supplied_items s ON s.id = r.supplied_item_id
     WHERE s.decision_attempt IS NOT NULL
       AND s.lesson_id IS NOT NULL
       AND r.recorded_at >= now() - interval '45 days'
),
of_items AS (
    SELECT DISTINCT ON (p.supplied_item_id) p.*, i.id AS item_id, i.item_key
      FROM proven p
      JOIN decisions.attempts t ON t.id = p.decision_attempt AND t.role = 'active'
      JOIN decisions.opportunities o ON o.id = t.opportunity_id AND o.point = 'lesson_supply'
      JOIN decisions.items i
        ON i.opportunity_id = o.id AND i.item_key ~ ('(^|/)lesson:' || p.lesson_id || '$')
     ORDER BY p.supplied_item_id, i.left_out_by IS NOT NULL, i.axis = 'situation_*', i.id
),
asked AS (
    SELECT p.*, q.axis, q.said, q.partial,
           'supplied_item:' || p.supplied_item_id || '/' || q.axis AS event
      FROM of_items p
     CROSS JOIN LATERAL (VALUES
           ('applicable', p.applicable, p.both_ways IS NOT TRUE),
           ('followed', p.followed, p.both_ways IS NOT TRUE)) AS q(axis, said, partial)
),
seen AS (
    SELECT jsonb_build_object(
               'point', 'lesson_supply', 'axis', a.axis, 'item_key', a.item_key,
               'item_id', a.item_id,
               'state', CASE WHEN a.said IS NULL THEN 'unknown' ELSE 'settled' END,
               'value', a.said::text, 'writer', a.writer, 'source', 'lesson_receipt',
               'source_version', 1, 'source_key', a.event, 'partial', a.partial,
               'observed_at', least(coalesce(a.exposed_at, a.supplied_at), a.available_at),
               'available_at', a.available_at,
               'detail', jsonb_build_object(
                   'about', a.axis, 'supplied_item_id', a.supplied_item_id,
                   'attempt', a.decision_attempt, 'chance', a.chance, 'revision', a.revision,
                   'verdict', a.verdict, 'unsettled', a.unsettled, 'read_by', a.source,
                   'event', a.source_key, 'before_supply', a.before_supply,
                   'action_failed', a.action_failed)) AS row
      FROM asked a
     WHERE NOT EXISTS (SELECT 1 FROM decisions.evidence e
                        WHERE e.point = 'lesson_supply' AND e.axis = a.axis
                          AND e.item_key = a.item_key AND e.source = 'lesson_receipt'
                          AND e.source_key = a.event AND NOT e.withdrawn
                          AND (e.detail ->> 'revision')::integer = a.revision)
    UNION ALL
    SELECT to_jsonb(gone) || '{"withdrawn": true}'
      FROM (SELECT DISTINCT ON (e.axis, e.item_key, e.source_key) e.*
              FROM decisions.evidence e
             WHERE e.point = 'lesson_supply' AND e.source = 'lesson_receipt'
             ORDER BY e.axis, e.item_key, e.source_key, e.observation DESC) gone
     WHERE NOT gone.withdrawn
       AND NOT EXISTS (SELECT 1 FROM decisions.lesson_receipts r
                        WHERE r.supplied_item_id = (gone.detail ->> 'supplied_item_id')::bigint)
)
SELECT decisions.observe(jsonb_agg(row)) FROM seen
