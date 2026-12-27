INSERT INTO decisions.capture_backfills AS b (job, before_id, done, rows_read, rows_added)
VALUES ($1, $2, $3, $4, $5)
ON CONFLICT (job) DO UPDATE
   SET before_id = least(b.before_id, excluded.before_id),
       done = b.done OR excluded.done,
       rows_read = b.rows_read + excluded.rows_read,
       rows_added = b.rows_added + excluded.rows_added,
       updated_at = now()
