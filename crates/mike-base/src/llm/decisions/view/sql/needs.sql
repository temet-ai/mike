-- What the shared trainer asks for at each question that has examples. A run keeps the policy it was
-- judged by, so these terms count only where none has run.
WITH have AS (
    SELECT e.variant, e.axis, bool_or(e.features::text LIKE '%"opt/%') AS ranked
      FROM decisions.learning_evidence e
     WHERE e.point = $1 AND e.role = 'fit'
     GROUP BY e.variant, e.axis
)
SELECT DISTINCT ON (h.variant, h.axis)
       h.variant, h.axis, h.ranked, p.min_test_groups AS groups, p.min_class_examples AS per_answer,
       EXISTS (SELECT 1 FROM decisions.learning_runs r
                WHERE r.point = $1 AND r.variant = h.variant AND r.axis = h.axis) AS has_run
  FROM have h
  LEFT JOIN decisions.learning_policies p ON p.point = $1 AND p.axis IN (h.axis, '*')
 WHERE $1 <> 'lesson_supply'
 ORDER BY h.variant, h.axis, p.axis = '*'
