WITH used AS (
    SELECT DISTINCT ON (l.id, l.revision)
           l.id, l.revision, i.id AS supplied_item_id, p.available_at, s.kind
      FROM decisions.lesson_receipts p
      JOIN memory.supplied_items i ON i.id = p.supplied_item_id
      JOIN sessions.sessions s ON s.id = i.session_id
      JOIN memory.lessons l ON l.id = i.lesson_id
     WHERE p.verdict = 'used'
       AND p.writer = 'session'
       AND p.available_at >= $1
       AND s.kind IN ('stage', 'fleet_seat')
       AND l.created_at <= i.supplied_at
     ORDER BY l.id, l.revision, p.available_at, i.id
)
SELECT decisions.observe(coalesce(jsonb_agg(jsonb_build_object(
           'point', 'lesson_audience', 'axis', 'audience_*',
           'item_key', 'lesson:' || u.id || '/rev:' || u.revision,
           'state', 'settled', 'value', 'any', 'writer', 'session', 'source', 'used_unattended',
           'source_version', 1, 'source_key', 'supplied_item:' || u.supplied_item_id,
           'partial', true, 'observed_at', u.available_at, 'available_at', u.available_at,
           'detail', jsonb_build_object('session_kind', u.kind))), '[]'::jsonb))
  FROM used u
 WHERE NOT EXISTS (SELECT 1 FROM decisions.evidence e
                    WHERE e.point = 'lesson_audience' AND e.axis = 'audience_*'
                      AND e.item_key = 'lesson:' || u.id || '/rev:' || u.revision
                      AND e.source = 'used_unattended')
