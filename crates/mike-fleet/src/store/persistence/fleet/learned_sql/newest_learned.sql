SELECT max(e.available_at)
  FROM decisions.learning_examples e
 WHERE e.point = $1
   AND e.source = $2
