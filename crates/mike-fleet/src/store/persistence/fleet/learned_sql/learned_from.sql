SELECT e.id, e.item_key, e.source_key
  FROM (SELECT DISTINCT ON (x.variant, x.axis, x.item_key, x.source_key) x.id, x.item_key, x.source_key, x.withdrawn
          FROM decisions.learning_examples x
         WHERE x.point = $1
           AND x.source = $2
           AND x.source_version = $3
           AND x.decided_at >= $4
           AND x.item_key = ANY ($5)
         ORDER BY x.variant, x.axis, x.item_key, x.source_key, x.revision DESC) e
 WHERE NOT e.withdrawn
