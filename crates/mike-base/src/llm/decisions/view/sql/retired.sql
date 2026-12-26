WITH labels AS (
    SELECT l.point, count(DISTINCT l.record_id) AS labelled
      FROM decisions.labels l
     WHERE l.point = ANY($1)
     GROUP BY l.point
)
SELECT r.point, count(*) AS records, min(r.created_at) AS first_at, max(r.created_at) AS last_at,
       array_agg(DISTINCT r.question_set) AS question_sets, coalesce(max(l.labelled), 0) AS labelled
  FROM decisions.records r
  LEFT JOIN labels l USING (point)
 WHERE r.point = ANY($1)
 GROUP BY r.point
