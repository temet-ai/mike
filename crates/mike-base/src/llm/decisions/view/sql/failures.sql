-- An error can quote the text a model was sent. It is shown only when the newest decision that has it may
-- show its text; the others count without their words.
WITH kinds AS (
    SELECT r.outcome, left(r.error, 400) AS error, count(*) AS count, max(r.created_at) AS last_at,
           max(r.id) AS newest
      FROM decisions.records r
     WHERE r.point = $1 AND r.created_at >= $2 AND r.mode IN ('on', 'shadow') AND r.outcome <> 'ok'
     GROUP BY 1, 2
     ORDER BY count(*) DESC, max(r.created_at) DESC
     LIMIT 20
)
SELECT k.outcome, shown.error, sum(k.count)::bigint AS count, max(k.last_at) AS last_at
  FROM kinds k
 CROSS JOIN LATERAL (
       SELECT CASE WHEN k.error IS NOT NULL AND decisions.why_text_is_held(k.newest) IS NULL
                   THEN k.error END AS error) shown
 GROUP BY 1, 2
 ORDER BY 3 DESC, 4 DESC
