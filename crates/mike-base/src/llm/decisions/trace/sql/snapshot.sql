WITH given AS (
    SELECT o.id, o.state_hash, nullif(o.state, 'null'::jsonb) AS state,
           nullif(o.questions, 'null'::jsonb) AS questions, o.features, t.sources,
           ARRAY(SELECT jsonb_array_elements_text(t.missing)) AS missing,
           ARRAY(SELECT jsonb_array_elements_text(t.cut)) AS cut, t.feature_version, t.encoder
      FROM jsonb_to_recordset($1) AS e(opportunity jsonb)
     CROSS JOIN LATERAL jsonb_to_record(e.opportunity) AS o(
           id uuid, state_hash text, state jsonb, questions jsonb, features jsonb, subject jsonb)
     CROSS JOIN LATERAL jsonb_to_record(o.subject -> 'trace') AS t(
           sources jsonb, missing jsonb, cut jsonb, feature_version text, encoder text)
),
asked AS (
    SELECT g.id, jsonb_object_agg(q.key, q.value) AS questions
      FROM given g
     CROSS JOIN LATERAL jsonb_each(g.questions) q
     GROUP BY g.id
),
numbers AS (
    SELECT g.id, jsonb_object_agg(q.key, q.value) AS features, min(g.feature_version) AS version
      FROM given g
     CROSS JOIN LATERAL jsonb_each(g.features) q
     GROUP BY g.id
)
INSERT INTO decisions.snapshots
       (opportunity_id, state_hash, state, questions, features, sources, missing, cut, feature_version, encoder)
SELECT DISTINCT ON (g.id)
       g.id, g.state_hash, g.state, a.questions, coalesce(n.features, '{}'), g.sources, g.missing,
       g.cut, CASE WHEN n.id IS NULL THEN g.feature_version ELSE n.version END, g.encoder
  FROM given g
  LEFT JOIN asked a ON a.id = g.id
  LEFT JOIN numbers n ON n.id = g.id
 ORDER BY g.id, g.state IS NULL
ON CONFLICT (opportunity_id) DO UPDATE
   SET state = coalesce(snapshots.state, excluded.state),
       questions = CASE WHEN excluded.questions IS NULL THEN snapshots.questions
                        ELSE excluded.questions || coalesce(snapshots.questions, '{}') END,
       features = excluded.features || snapshots.features,
       feature_version = CASE WHEN snapshots.features = '{}' THEN excluded.feature_version
                              ELSE snapshots.feature_version END,
       text_withdrawn_at = NULL
 WHERE snapshots.state IS NULL AND excluded.state IS NOT NULL
    OR NOT coalesce(snapshots.questions, '{}') @> coalesce(excluded.questions, '{}')
    OR NOT snapshots.features @> excluded.features
