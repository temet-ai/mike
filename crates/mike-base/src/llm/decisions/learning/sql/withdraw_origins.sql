WITH newest AS MATERIALIZED (
    SELECT DISTINCT ON (e.item_key, e.source, e.source_version, e.source_key) e.*
      FROM decisions.learning_examples e
     WHERE e.point = $1 AND e.variant = $2 AND e.axis = $3
     ORDER BY e.item_key, e.source, e.source_version, e.source_key, e.revision DESC
), origins_read AS MATERIALIZED (
    SELECT n.id AS example_id, o.kind, o.id, o.digest
      FROM newest n
     CROSS JOIN LATERAL jsonb_to_recordset(n.origins) AS o (kind text, id text, digest text)
     WHERE NOT n.withdrawn
), origins_named AS MATERIALIZED (
    SELECT DISTINCT kind, id FROM origins_read
),
