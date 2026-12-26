UPDATE decisions.learning_texts t
   SET ask = NULL, erased_at = now(), erased_why = gone.why
  FROM (SELECT kept.example_id,
               CASE WHEN newest.withdrawn THEN 'withdrawn'
                    WHEN newest.id <> e.id THEN 'replaced'
                    WHEN kept.expires_at <= now() THEN 'expired' END AS why
          FROM decisions.learning_texts kept
          JOIN decisions.learning_examples e ON e.id = kept.example_id
         CROSS JOIN LATERAL (
               SELECT n.id, n.withdrawn
                 FROM decisions.learning_examples n
                WHERE (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
                    = (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
                ORDER BY n.revision DESC
                LIMIT 1) newest
         WHERE kept.ask IS NOT NULL) gone
 WHERE gone.example_id = t.example_id AND gone.why IS NOT NULL
