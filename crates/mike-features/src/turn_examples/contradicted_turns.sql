WITH RECURSIVE held AS MATERIALIZED (
    SELECT DISTINCT ON (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
           e.point, e.axis, e.item_key, e.source, e.source_key, e.target, e.withdrawn
      FROM unnest($1::text[], $2::text[], $3::int[]) AS s (point, source, version)
      JOIN decisions.learning_examples e
        ON e.point = s.point AND e.source = s.source AND e.source_version = s.version
     ORDER BY e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key,
              e.revision DESC
), looked_at AS MATERIALIZED (
    SELECT DISTINCT substring(h.source_key FROM '^turn:([0-9]{1,18})/')::bigint AS id
      FROM held h
     CROSS JOIN LATERAL (
           SELECT o.id, o.state, o.value, o.withdrawn
             FROM decisions.evidence o
            WHERE o.point = h.point AND o.axis = h.axis AND o.item_key = h.item_key AND o.source = h.source
            ORDER BY o.id DESC
            LIMIT 1) own
      LEFT JOIN LATERAL (
           SELECT o.id, o.state
             FROM decisions.evidence o
            WHERE h.source = $5
              AND o.point = h.point AND o.axis = h.axis AND o.item_key = h.item_key AND o.source = $4
            ORDER BY o.id DESC
            LIMIT 1) direct ON true
     WHERE NOT h.withdrawn
       AND h.source_key ~ '^turn:[0-9]{1,18}/'
       AND (own.withdrawn OR own.state <> 'settled' OR own.value IS DISTINCT FROM h.target
            OR (direct.state = 'unknown' AND direct.id > own.id))
     ORDER BY id
     LIMIT $6
