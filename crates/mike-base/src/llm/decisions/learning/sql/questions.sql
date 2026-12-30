SELECT DISTINCT e.point, e.variant, e.axis
  FROM decisions.learning_examples e
 ORDER BY e.point, e.variant, e.axis
