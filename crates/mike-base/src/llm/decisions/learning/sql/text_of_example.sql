SELECT e.source, e.source_version, e.source_key, e.ask_digest, coalesce(e.ask, call.ask) AS ask
  FROM decisions.learning_examples stored
  JOIN decisions.learning_evidence e
    ON e.point = stored.point AND e.variant = stored.variant AND e.axis = stored.axis
   AND e.item_key = stored.item_key AND e.id = stored.id
  LEFT JOIN LATERAL (
        SELECT decisions.learning_call(e.point, e.variant, e.axis, e.item_key, e.decided_at, $2) AS ask
         WHERE e.ask IS NULL AND e.ask_digest IS NULL) call ON true
 WHERE stored.id = $1 AND decisions.learning_example_stands(stored.id)
