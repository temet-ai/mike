SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION decisions.learning_proof_changed(of_artifact bigint)
RETURNS boolean LANGUAGE sql STABLE PARALLEL SAFE AS $$
    WITH made AS MATERIALIZED (
        SELECT r.point, r.variant, r.axis, r.test_ids, nullif(r.metrics -> 'live_test', 'null') AS live
          FROM decisions.learning_runs r
         WHERE r.artifact_id = of_artifact
         ORDER BY r.id
         LIMIT 1
    ), sources AS MATERIALIZED (
        SELECT DISTINCT ON (s.source) s.source, s.version, s.writer, s.role, s.measured_outcome_version
          FROM made m
          JOIN decisions.learning_sources s ON s.point = m.point AND s.axis IN (m.axis, '*')
         WHERE m.live IS NOT NULL
         ORDER BY s.source, s.axis = '*'
    )
    SELECT EXISTS (
        SELECT 1
          FROM made
         CROSS JOIN LATERAL unnest(made.test_ids) AS tested (id)
          JOIN decisions.learning_examples was ON was.id = tested.id
         CROSS JOIN LATERAL (
               SELECT n.withdrawn, n.target
                 FROM decisions.learning_examples n
                WHERE (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
                    = (was.point, was.variant, was.axis, was.item_key, was.source, was.source_version, was.source_key)
                ORDER BY n.revision DESC
                LIMIT 1) now_is
         WHERE now_is.withdrawn OR now_is.target <> was.target)
    OR EXISTS (
        SELECT 1
          FROM made
         CROSS JOIN LATERAL jsonb_array_elements(
               CASE WHEN made.live IS NULL THEN '[]'
                    WHEN jsonb_typeof(made.live -> 'example_ids') = 'array'
                     AND made.live -> 'example_ids' <> '[]' THEN made.live -> 'example_ids'
                    ELSE '[null]' END) AS measured (id)
          LEFT JOIN decisions.learning_examples was
            ON was.id = CASE WHEN jsonb_typeof(measured.id) = 'number'
                              AND measured.id::text ~ '^[1-9][0-9]{0,18}$'
                              AND measured.id <= '9223372036854775807'::jsonb
                             THEN measured.id::text::bigint END
           AND (was.point, was.variant, was.axis) = (made.point, made.variant, made.axis)
         CROSS JOIN LATERAL (
               SELECT bool_or(n.id = was.id AND s.role = 'fit'
                              AND s.measured_outcome_version = n.source_version) AS still_measured,
                      bool_or(n.target <> was.target) AS disputed
                 FROM (SELECT DISTINCT ON (e.source, e.source_version, e.source_key)
                              e.id, e.source, e.source_version, e.writer, e.target, e.withdrawn
                         FROM decisions.learning_examples e
                        WHERE (e.point, e.variant, e.axis, e.item_key)
                            = (was.point, was.variant, was.axis, was.item_key)
                        ORDER BY e.source, e.source_version, e.source_key, e.revision DESC) n
                 JOIN sources s ON s.source = n.source AND s.version = n.source_version
                               AND s.writer = n.writer AND s.role <> 'review'
                WHERE NOT n.withdrawn) proof
         WHERE proof.still_measured IS NOT TRUE OR proof.disputed
            OR decisions.learning_example_stands(was.id) IS NOT TRUE)
$$;

COMMENT ON FUNCTION decisions.learning_proof_changed(bigint) IS
    'Whether a test target changed or was withdrawn. A live comparison also requires its exact measured examples to remain current, approved and undisputed, with unchanged, eligible origins.';
