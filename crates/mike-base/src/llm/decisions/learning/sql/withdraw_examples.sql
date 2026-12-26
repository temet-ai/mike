WITH given AS MATERIALIZED (
    SELECT DISTINCT *
      FROM jsonb_to_recordset($1::jsonb) AS g(
           point text, variant text, axis text, item_key text, source text, source_version integer,
           source_key text)
), newest AS (
    SELECT DISTINCT ON (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key) e.*
      FROM given g
      JOIN decisions.learning_examples e
        ON (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
         = (g.point, g.variant, g.axis, g.item_key, g.source, g.source_version, g.source_key)
     ORDER BY e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key, e.revision DESC
)
INSERT INTO decisions.learning_examples
       (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
        target, incumbent, origins, writer, source, source_version, source_key, revision, withdrawn)
SELECT point, variant, axis, item_key, group_key, session_id, decided_at, available_at, '{}',
       target, incumbent, origins, writer, source, source_version, source_key, revision + 1, true
  FROM newest
 WHERE NOT withdrawn
RETURNING id
