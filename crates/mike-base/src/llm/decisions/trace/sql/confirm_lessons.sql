WITH sent AS (
    SELECT DISTINCT ON (e.attempt_id, l.lesson_id)
           e.id AS effect_id, e.attempt_id, e.chance, e.status, e.deliveries, l.lesson_id
      FROM decisions.effects e
      JOIN decisions.items i ON i.id = e.item_id
     CROSS JOIN LATERAL (
           SELECT substring(i.item_key FROM 'lesson:([0-9]+)$')::bigint AS lesson_id) l
     WHERE e.consumer = 'lesson_supply'
       AND e.action = 'sent'
       AND e.decided_at >= now() - interval '7 days'
       AND l.lesson_id IS NOT NULL
     ORDER BY e.attempt_id, l.lesson_id, e.id
),
arrived AS (
    SELECT w.effect_id, w.deliveries AS counted, min(s.supplied_at) AS supplied_at,
           count(*)::integer AS deliveries,
           (array_agg(s.id ORDER BY s.supplied_at, s.id))[1] AS supplied_item_id
      FROM sent w
      JOIN memory.supplied_items s
        ON s.decision_attempt = w.attempt_id AND s.lesson_id = w.lesson_id
       AND s.chance = coalesce(w.chance, 1)
     GROUP BY w.effect_id, w.deliveries
)
UPDATE decisions.effects e
   SET status = 'delivered', receipt = 'supplied_item:' || a.supplied_item_id,
       destination = 'supplied_item:' || a.supplied_item_id,
       delivered_at = a.supplied_at, deliveries = a.deliveries, failure = NULL
  FROM arrived a
 WHERE e.id = a.effect_id AND a.deliveries <> a.counted
