-- Lessons are chosen by a fit of their own (memory.lesson_selection_fits), shown beside the others.
-- $2: the variant they answer. What the shared trainer fits for it is only a comparison: it has a name
-- of its own here, and no model to put in force.
-- The newest 20 of each question, so a question that is fitted often cannot push out the others.
WITH fits AS (
    SELECT 'run:' || r.id AS key, r.id,
           CASE WHEN r.variant = $2 THEN r.variant || '_comparison' ELSE r.variant END AS variant,
           r.axis, r.finished_at AS at,
           r.manifest_digest AS manifest, r.decision, r.reason, r.windows, r.counts, r.metrics,
           r.policy, CASE WHEN r.variant <> $2 THEN r.artifact_id END AS artifact_id,
           r.compared_with, r.code_version,
           cardinality(r.train_ids) AS train, cardinality(r.calibration_ids) AS calibration,
           cardinality(r.test_ids) AS test, cardinality(r.reserved_ids) AS reserved
      FROM decisions.learning_runs r
     WHERE r.point = $1
    UNION ALL
    SELECT 'lessons:' || f.id, f.id, 'lesson_selection_v' || f.feature_version, 'applicable',
           f.fitted_at, f.manifest,
           came.result, came.said,
           jsonb_strip_nulls(jsonb_build_object(
               'from', f.report #> '{train,from}',
               'calibration_from', f.report #> '{calibration,from}',
               'test_from', f.report #> '{test,from}', 'to', f.report #> '{test,to}')),
           '{}'::jsonb, f.report, '{}'::jsonb,
           CASE WHEN f.model IS NOT NULL THEN f.id END, f.compared_with_id, NULL,
           (f.report #>> '{train,rows}')::integer, (f.report #>> '{calibration,rows}')::integer,
           (f.report #>> '{test,rows}')::integer, NULL
      FROM memory.lesson_selection_fits f
      JOIN memory.lesson_fit_results came ON came.fit_id = f.id
     WHERE $1 = 'lesson_supply'
)
SELECT key, id, variant, axis, at, manifest, decision, reason, windows, counts, metrics, policy,
       artifact_id, compared_with, code_version, train, calibration, test, reserved
  FROM (SELECT f.*, row_number() OVER (PARTITION BY f.variant, f.axis ORDER BY f.at DESC, f.key DESC) AS place
          FROM fits f) f
 WHERE place <= 20
 ORDER BY at DESC, key DESC
 LIMIT 200
