UPDATE decisions.learning_examples e
   SET features = '{}'
  FROM decisions.learning_examples gone
 WHERE gone.id = ANY($1)
   AND (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
     = (gone.point, gone.variant, gone.axis, gone.item_key, gone.source, gone.source_version, gone.source_key)
   AND e.features <> '{}'
