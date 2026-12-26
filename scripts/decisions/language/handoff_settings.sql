WITH run AS (
    SELECT * FROM decisions.learning_runs WHERE id = :'run_id'::bigint
), policy AS (
    SELECT p.* FROM decisions.learning_policies p
    JOIN run r ON p.point = r.point AND p.axis IN (r.axis, '*')
    ORDER BY p.axis = '*' LIMIT 1
), history AS (
    SELECT max(h.id) AS newest,
           count(*) FILTER (WHERE h.test_ids && r.test_ids AND h.manifest_digest <> r.manifest_digest
               AND (h.metrics #>> '{compared,pairs}')::bigint > 0) AS looks
    FROM run r JOIN decisions.learning_runs h USING (point, variant, axis)
)
SELECT json_build_object(
    'policy', to_jsonb(p) - 'point' - 'axis',
    'looks', h.looks,
    'latest_run_id', h.newest,
    'held_back', r.metrics ? 'held_back',
    'active_artifact_id', f.artifact_id
)
FROM run r CROSS JOIN history h
LEFT JOIN policy p ON true
LEFT JOIN decisions.learning_in_force f
    ON f.point = r.point AND f.variant = r.variant AND f.axis = r.axis;
