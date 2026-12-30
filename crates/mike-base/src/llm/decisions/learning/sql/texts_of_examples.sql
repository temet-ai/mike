WITH wanted AS MATERIALIZED (
    SELECT point, variant, axis, item_key
      FROM decisions.learning_examples
     WHERE id = ANY($1)
)
SELECT e.id, e.source, e.source_version, e.source_key, e.ask_digest, coalesce(e.ask, call.ask) AS ask
  FROM decisions.learning_evidence e
  -- OFFSET 0: without it learning_call runs for every example, also where its answer is not used.
  LEFT JOIN LATERAL (
        SELECT decisions.learning_call(e.point, e.variant, e.axis, e.item_key, e.decided_at, false) AS ask
         WHERE e.ask IS NULL AND e.ask_digest IS NULL
        OFFSET 0) call ON true
 WHERE e.id = ANY($1)
   -- The keys as arrays, so that Postgres can use the index inside the view.
   AND e.point = ANY(ARRAY(SELECT point FROM wanted))
   AND e.variant = ANY(ARRAY(SELECT variant FROM wanted))
   AND e.axis = ANY(ARRAY(SELECT axis FROM wanted))
   AND e.item_key = ANY(ARRAY(SELECT item_key FROM wanted))
   AND decisions.learning_example_stands(e.id)
