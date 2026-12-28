-- The saved model of one run and the test rows that prove its scores can be worked out again here.
-- The reader refuses the run when any of its evidence was withdrawn or a test row no longer stands.
WITH run AS MATERIALIZED (
    SELECT r.id, r.point, r.variant, r.axis, r.artifact_id, r.finished_at, r.windows, r.policy, r.test_ids,
           r.train_ids || r.calibration_ids || r.test_ids AS learned_from, r.metrics -> 'learning_curve' -> -1 AS curve, a.model
      FROM decisions.learning_runs r
      JOIN decisions.learning_artifacts a
        ON (a.id, a.point, a.variant, a.axis) = (r.artifact_id, r.point, r.variant, r.axis)
     WHERE r.id = $(run)
), evidence AS MATERIALIZED (
    SELECT e.id, e.features, e.target
      FROM run r JOIN decisions.learning_evidence e USING (point, variant, axis)
), tested AS (
    SELECT u.position, e.features, e.target
      FROM run r
     CROSS JOIN LATERAL unnest(r.test_ids) WITH ORDINALITY u (id, position)
      JOIN evidence e ON e.id = u.id
     WHERE decisions.learning_example_stands(e.id)
), today AS (
    SELECT a.answerer_revision, a.origin = 'rule' AS by_rule
      FROM run r
      JOIN decisions.opportunities o ON o.point = r.point AND o.variant = r.variant
       AND o.first_asked_at >= (r.windows ->> 'test_from')::timestamptz
       AND o.origin = 'live' AND o.mode = 'on' AND o.eligibility = 'eligible'
      JOIN decisions.items i ON i.opportunity_id = o.id AND i.axis = r.axis AND i.left_out_by IS NULL
      JOIN decisions.attempt_answers w ON w.item_id = i.id AND w.decides
      JOIN decisions.attempts a ON a.id = w.attempt_id AND a.role = 'active'
     ORDER BY a.asked_at DESC, a.id LIMIT 1
)
SELECT row FROM (
    SELECT 0 AS position, jsonb_build_object(
               'run', id, 'point', point, 'variant', variant, 'axis', axis, 'artifact', artifact_id,
               'fitted_at', finished_at, 'test_from', windows -> 'test_from', 'policy', policy, 'model', model,
               'test', cardinality(test_ids), 'expected_right', curve -> 'test_right',
               'expected_loss', curve -> 'test_log_loss',
               'withdrawn', (SELECT count(*) FROM (SELECT unnest(learned_from) EXCEPT SELECT id FROM evidence) gone),
               'in_use', EXISTS (SELECT FROM decisions.learning_in_force f
                                  WHERE (f.point, f.variant, f.axis) = (run.point, run.variant, run.axis)),
               'today', (SELECT to_jsonb(today) FROM today)) AS row
      FROM run
    UNION ALL
    SELECT position, jsonb_build_object('features', features, 'target', target) FROM tested) found
 ORDER BY position;
