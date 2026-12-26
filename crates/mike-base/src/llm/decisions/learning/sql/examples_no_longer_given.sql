WITH given AS MATERIALIZED (
    SELECT *
      FROM jsonb_to_recordset($4::jsonb) AS g(
           variant text, axis text, item_key text, source_key text)
), newest AS (
    SELECT DISTINCT ON (variant, axis, item_key, source_key)
           variant, axis, item_key, source_key, withdrawn
      FROM decisions.learning_examples
     WHERE point = $1 AND source = $2 AND source_version = $5 AND decided_at >= $3
     ORDER BY variant, axis, item_key, source_key, revision DESC
)
SELECT n.variant, n.axis, n.item_key, n.source_key
  FROM newest n
 WHERE NOT n.withdrawn
   AND NOT EXISTS (SELECT 1 FROM given g
                    WHERE (g.variant, g.axis, g.item_key, g.source_key)
                        = (n.variant, n.axis, n.item_key, n.source_key))
