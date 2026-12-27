SELECT to_regclass('decisions.session_observations') IS NOT NULL AS there \gset
\if :there
SELECT jsonb_build_object('view', true);
WITH examples AS MATERIALIZED (
    SELECT e.id, e.source_key, e.origins
      FROM decisions.learning_evidence e
     WHERE e.source = 'session_observation_v1' AND decisions.learning_example_stands(e.id)
), trained AS MATERIALIZED (
    SELECT t.id, max(r.id) AS last_fit
      FROM decisions.learning_runs r
     CROSS JOIN LATERAL unnest(r.train_ids) t (id)
     WHERE r.artifact_id IS NOT NULL AND t.id IN (SELECT id FROM examples)
     GROUP BY t.id
)
SELECT jsonb_build_object('note', n.note_uuid, 'item_id', v.item_id,
                          'example', e.id, 'last_fit', t.last_fit)
  FROM decisions.session_observations v
  JOIN workspace.session_notes n ON n.id = v.note_id
  LEFT JOIN examples e ON e.source_key = 'item:' || v.item_id
                      AND e.origins @> jsonb_build_array(jsonb_build_object(
                           'kind', 'session_note', 'id', v.note_id::text, 'digest', v.note_digest))
  LEFT JOIN trained t ON t.id = e.id
 WHERE n.note_uuid IN (SELECT (g.one #>> '{}')::uuid FROM jsonb_array_elements($(notes)) g (one));
\endif
