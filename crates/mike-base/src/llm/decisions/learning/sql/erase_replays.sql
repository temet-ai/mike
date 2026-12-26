UPDATE decisions.learning_replays r
   SET answers = NULL,
       answer = CASE WHEN NOT newest.withdrawn THEN r.answer END,
       error = CASE WHEN newest.withdrawn THEN coalesce(r.error, 'withdrawn') ELSE r.error END
  FROM decisions.learning_examples e
 CROSS JOIN LATERAL (
       SELECT n.id, n.withdrawn
         FROM decisions.learning_examples n
        WHERE (n.point, n.variant, n.axis, n.item_key, n.source, n.source_version, n.source_key)
            = (e.point, e.variant, e.axis, e.item_key, e.source, e.source_version, e.source_key)
        ORDER BY n.revision DESC
        LIMIT 1) newest
 WHERE e.id = r.example_id
   AND ((newest.withdrawn AND r.answer IS NOT NULL)
        OR (r.answers IS NOT NULL
            AND (newest.withdrawn OR newest.id <> e.id
                 OR e.decided_at + make_interval(days => $1) <= now())))
