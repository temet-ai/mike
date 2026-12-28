-- Check that this model is still a candidate before reading its full cohort.
-- challengers/cohort.sql proves eligibility for every partition and supplies the test rows.
WITH run AS MATERIALIZED (
    SELECT r.id, r.point, r.variant, r.axis, r.artifact_id, r.finished_at, r.windows, r.policy,
           r.manifest_digest, a.digest AS model_digest
      FROM decisions.learning_runs r
      JOIN decisions.learning_artifacts a
        ON (a.id, a.point, a.variant, a.axis) = (r.artifact_id, r.point, r.variant, r.axis)
     WHERE r.id = $(run)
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
SELECT jsonb_build_object(
           'run', id, 'point', point, 'variant', variant, 'axis', axis, 'artifact', artifact_id,
           'fitted_at', finished_at, 'test_from', windows -> 'test_from', 'policy', policy,
           'manifest_digest', manifest_digest, 'model_digest', model_digest,
           'in_use', EXISTS (SELECT FROM decisions.learning_in_force f
                              WHERE (f.point, f.variant, f.axis) = (run.point, run.variant, run.axis)),
           'today', (SELECT to_jsonb(today) FROM today))
  FROM run;
