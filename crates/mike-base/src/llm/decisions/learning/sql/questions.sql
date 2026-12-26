SELECT e.point, e.variant, e.axis, max(e.id) AS newest_example
  FROM decisions.learning_examples e
 GROUP BY e.point, e.variant, e.axis
 ORDER BY e.point, e.variant, e.axis
