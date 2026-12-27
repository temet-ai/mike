SELECT held.point, held.variant, held.axis, held.item_key, held.source, held.source_version, held.source_key
  FROM (SELECT DISTINCT ON (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
               e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key, e.withdrawn
          FROM unnest($1::text[], $2::text[], $3::int[]) AS s (point, source, version)
          JOIN decisions.learning_examples e
            ON e.point = s.point AND e.source = s.source AND e.source_version = s.version
         WHERE substring(e.source_key FROM '^turn:([0-9]{1,18})/')::bigint = ANY($4)
         ORDER BY e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key,
                  e.revision DESC) held
 WHERE NOT held.withdrawn
