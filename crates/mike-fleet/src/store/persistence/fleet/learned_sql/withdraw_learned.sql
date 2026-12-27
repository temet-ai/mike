INSERT INTO decisions.learning_examples
       (point, variant, axis, item_key, group_key, session_id, decided_at, available_at, features,
        target, incumbent, origins, writer, source, source_version, source_key, revision, withdrawn)
SELECT e.point, e.variant, e.axis, e.item_key, e.group_key, e.session_id, e.decided_at, e.available_at, '{}',
       e.target, e.incumbent, e.origins, e.writer, e.source, e.source_version, e.source_key, e.revision + 1, true
  FROM decisions.learning_examples e
 WHERE e.id = ANY ($1)
ON CONFLICT DO NOTHING
