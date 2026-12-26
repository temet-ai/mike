INSERT INTO decisions.capture_backfills AS b
       (job, before_id, rows_read, rows_added, left_out)
VALUES ($1, $2, $3, $4, $5)
ON CONFLICT (job) DO UPDATE
   SET before_id = least(b.before_id, excluded.before_id),
       rows_read = b.rows_read + excluded.rows_read,
       rows_added = b.rows_added + excluded.rows_added,
       left_out = (SELECT coalesce(jsonb_object_agg(reason, times), '{}'::jsonb)
                     FROM (SELECT c.key AS reason, sum(c.value::bigint) AS times
                             FROM (SELECT * FROM jsonb_each_text(b.left_out)
                                   UNION ALL
                                   SELECT * FROM jsonb_each_text(excluded.left_out)) c
                            GROUP BY c.key) counted),
       updated_at = now()
