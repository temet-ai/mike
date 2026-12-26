SELECT l.label_source AS source, l.writer, l.whole_point,
       count(*) FILTER (WHERE l.is_right) AS "right",
       count(*) FILTER (WHERE NOT l.is_right) AS wrong,
       max(l.labelled_at) AS last_at
  FROM decisions.labels l
 WHERE l.point = $1 AND l.decided_at >= $2
 GROUP BY 1, 2, 3
 ORDER BY 2, 1
