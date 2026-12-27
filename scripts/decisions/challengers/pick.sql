-- Choose before filtering. A newer failed or ineligible run retires an old candidate.
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '5s';
SET LOCAL lock_timeout = '2s';
SET LOCAL timezone = 'UTC';

WITH latest AS (
    SELECT DISTINCT ON (point, variant, axis)
           id, point, variant, axis, artifact_id, finished_at, metrics
    FROM decisions.learning_runs
    ORDER BY point, variant, axis, finished_at DESC, id DESC
)
SELECT jsonb_build_object('run_id', r.id, 'point', r.point, 'variant', r.variant,
                          'axis', r.axis, 'finished_at', r.finished_at)
FROM latest r
JOIN decisions.learning_artifacts a
  ON (a.id, a.point, a.variant, a.axis) = (r.artifact_id, r.point, r.variant, r.axis)
WHERE r.finished_at <= now() AND a.format = 1 AND a.model->>'kind' = 'yes_no'
  AND (r.metrics->>'learner_version')::integer >= 2
  AND coalesce(r.metrics #>> '{context_reader,selected}', 'false') = 'false'
  AND r.metrics->'learning_curve'->-1 @> '{"percent":100,"measured":true}'
ORDER BY r.point, r.variant, r.axis;

ROLLBACK;
