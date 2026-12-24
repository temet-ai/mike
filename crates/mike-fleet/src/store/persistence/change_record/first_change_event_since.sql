-- An event is recorded within moments of its time, so the walk back from the newest event ends at
-- the first one that is more than an hour older than the time asked for.
WITH older AS (
    SELECT max(o.id) AS id
      FROM workspace.change_events o
     WHERE o.checkout = $1
       AND o.at < $2::timestamptz - interval '1 hour'
)
SELECT e.id
  FROM workspace.change_events e
 WHERE e.checkout = $1
   AND e.id > COALESCE((SELECT older.id FROM older), 0)
   AND e.at >= $2
 ORDER BY e.id
 LIMIT 1
