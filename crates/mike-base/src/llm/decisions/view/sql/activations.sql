-- Who took a lesson fit back is stored with it. $2: the lesson fit in force, see selected.sql. A lesson fit that
-- made way for a newer one is shown by the change to the newer one alone.
WITH lesson_fits AS (
    SELECT f.*, 'lesson_selection_v' || f.feature_version AS variant,
           coalesce(f.id = $2, false) AS in_force,
           f.taken_back_by = 'mike' AS by_mike, came.in_use_from,
           EXISTS (SELECT 1 FROM memory.lesson_selection_fits newer
                    WHERE newer.compared_with_id = f.id AND newer.decision = 'activated') AS made_way
      FROM memory.lesson_selection_fits f
      JOIN memory.lesson_fit_results came ON came.fit_id = f.id
     WHERE f.decision = 'activated' AND $1 = 'lesson_supply'
),
changes AS (
    SELECT 'run:' || a.id AS key, a.id, a.variant, a.axis, a.artifact_id, a.previous_id, a.cause,
           a.reason, a.run_id, a.activated_at AS at, m.digest, f.id IS NOT NULL AS in_force
      FROM decisions.learning_activations a
      LEFT JOIN decisions.learning_artifacts m ON m.id = a.artifact_id
      LEFT JOIN decisions.learning_in_force f ON f.id = a.id
     WHERE a.point = $1
    UNION ALL
    SELECT 'lessons:' || id, id, variant, 'applicable', id, compared_with_id, 'better', reason, id,
           in_use_from, NULL, in_force
      FROM lesson_fits
    UNION ALL
    SELECT 'lessons:' || id || ':back', id, variant, 'applicable', NULL, id,
           CASE WHEN by_mike THEN 'worse_in_use' ELSE 'by_hand' END, taken_back_why, id,
           taken_back_at, NULL, false
      FROM lesson_fits WHERE taken_back_at IS NOT NULL AND NOT made_way
)
SELECT * FROM changes ORDER BY at DESC, key DESC LIMIT 50
