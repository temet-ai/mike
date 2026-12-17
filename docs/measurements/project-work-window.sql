WITH change AS (
  SELECT installed_on FROM _sqlx_migrations WHERE description = 'project work' AND success
), boots AS (
  SELECT machine_uuid, started_at, stopped_at, heartbeat_at,
         coalesce(stopped_at, heartbeat_at, started_at) AS ended_at,
         coalesce('lesson_upkeep' = ANY (known_roles), false) AS has_change
    FROM state.boots
), ordered AS (
  SELECT b.*, lag(ended_at) OVER w AS prev_ended, lag(has_change) OVER w AS prev_has
    FROM boots b WINDOW w AS (PARTITION BY machine_uuid ORDER BY started_at)
), machines AS (
  SELECT machine_uuid,
         max(greatest(started_at, prev_ended)) FILTER (WHERE has_change AND
             (prev_has IS NOT TRUE OR started_at - prev_ended > interval '15 minutes')) AS since,
         (array_agg(has_change AND stopped_at IS NULL AND heartbeat_at > now() - interval '10 minutes'
                    ORDER BY started_at DESC))[1] AS live
    FROM ordered GROUP BY machine_uuid
  HAVING max(ended_at) > (SELECT installed_on - interval '1 day' FROM change)
)
SELECT max(since) AS lo, max(since) + interval '24 hours' AS hi, count(*) AS machines
  FROM machines
HAVING count(*) > 0 AND count(*) = count(since) AND bool_and(live)
   AND max(since) + interval '25 hours' <= now()
