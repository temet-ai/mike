, fallen AS MATERIALIZED (
    SELECT o.example_id
      FROM origins_read o
      LEFT JOIN origins_now now ON now.kind = o.kind AND now.id = o.id
     WHERE now.digest IS NULL OR now.digest <> coalesce(o.digest, now.digest)
    UNION
    SELECT n.id
      FROM newest n
      LEFT JOIN origin_sessions s ON s.id = n.session_id AND NOT s.is_left_out
     WHERE NOT n.withdrawn AND n.session_id IS NOT NULL AND s.id IS NULL
), written AS (
    INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
            target, incumbent, origins, writer, source, source_version, source_key, revision, withdrawn)
    SELECT point, variant, axis, item_key, group_key, session_id, decided_at, available_at, '{}',
           target, incumbent, origins, writer, source, source_version, source_key, revision + 1, true
      FROM newest
     WHERE id IN (SELECT example_id FROM fallen)
    RETURNING id
)
SELECT id FROM written
UNION ALL
SELECT n.id
  FROM newest n
 WHERE n.withdrawn
   AND EXISTS (SELECT 1
                 FROM decisions.learning_examples e
                WHERE (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
                    = (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
                  AND e.features <> '{}')
