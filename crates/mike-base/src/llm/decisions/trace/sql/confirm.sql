WITH given AS (
    SELECT d.consumer, d.destination,
           min(d.receipt) FILTER (WHERE d.failure IS NULL) AS receipt,
           min(d.at) FILTER (WHERE d.failure IS NULL) AS arrived_at,
           array_agg(DISTINCT d.receipt) FILTER (WHERE d.failure IS NULL) AS receipts,
           max(d.failure) AS failure
      FROM jsonb_to_recordset($1) AS d(
           consumer text, destination text, receipt text, at timestamptz, failure text)
     WHERE d.destination <> ''
     GROUP BY d.consumer, d.destination
)
UPDATE decisions.effects e
   SET status = CASE WHEN g.receipt IS NOT NULL OR e.status = 'delivered' THEN 'delivered' ELSE 'not_delivered' END,
       receipt = coalesce(e.receipt, g.receipt),
       delivered_at = least(e.delivered_at, g.arrived_at),
       deliveries = e.deliveries + cardinality(array_remove(coalesce(g.receipts, '{}'), e.receipt)),
       failure = CASE WHEN g.receipt IS NOT NULL OR e.status = 'delivered' THEN NULL ELSE g.failure END
  FROM given g
 WHERE e.destination = g.destination AND e.consumer = g.consumer AND e.destination <> ''
   AND e.status <> 'no_action'
