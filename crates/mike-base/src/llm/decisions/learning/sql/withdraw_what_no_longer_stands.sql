WITH newest AS MATERIALIZED (
    SELECT DISTINCT ON (e.item_key, e.source, e.source_version, e.source_key) e.*
      FROM decisions.learning_examples e
     WHERE e.point = $1 AND e.variant = $2 AND e.axis = $3
     ORDER BY e.item_key, e.source, e.source_version, e.source_key, e.revision DESC
), written AS (
    INSERT INTO decisions.learning_examples
           (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
            target, incumbent, origins, writer, source, source_version, source_key, revision, withdrawn)
    SELECT point, variant, axis, item_key, group_key, session_id, decided_at, available_at, '{}',
           target, incumbent, origins, writer, source, source_version, source_key, revision + 1, true
      FROM newest
     WHERE NOT withdrawn AND NOT decisions.learning_example_stands(id)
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
