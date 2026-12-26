SELECT e.id
  FROM unnest($1::bigint[]) WITH ORDINALITY AS w(id, place)
  JOIN decisions.learning_examples e ON e.id = w.id
 WHERE NOT EXISTS (SELECT 1 FROM decisions.learning_replays r
                    WHERE r.example_id = e.id AND r.model = $2)
 ORDER BY w.place
