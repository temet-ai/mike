SELECT DISTINCT ON (o.attempt_id) o.id, o.attempt_id, o.offered_at
  FROM projects.pair_offers o
  JOIN decisions.effects e ON e.attempt_id = o.attempt_id AND e.destination = o.attempt_id::text
 WHERE e.consumer = $1 AND e.status = 'intended'
 ORDER BY o.attempt_id, o.id
