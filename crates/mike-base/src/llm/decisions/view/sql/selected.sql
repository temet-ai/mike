-- The fitted model chosen to answer each question. Chosen says nothing about loaded or used.
-- $2: the lesson fit in force. Whether a stored one can be used is known to store/persistence/lesson_fits.rs alone.
SELECT f.point, f.variant, f.axis, f.artifact_id AS model, a.digest, f.activated_at AS since,
       f.reason, 'shared' AS kind
  FROM decisions.learning_in_force f
  JOIN decisions.learning_artifacts a ON a.id = f.artifact_id
 WHERE f.point = ANY($1)
UNION ALL
SELECT 'lesson_supply', 'lesson_selection_v' || l.feature_version, 'applicable', l.id,
       'lesson_selection:' || l.id, came.in_use_from, l.reason, 'lessons'
  FROM memory.lesson_selection_fits l
  JOIN memory.lesson_fit_results came ON came.fit_id = l.id
 WHERE l.id = $2
