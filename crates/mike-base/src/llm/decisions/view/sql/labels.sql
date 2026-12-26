-- One verdict per decision and kind of writer: the best writer's newest.
WITH labelled AS (
    SELECT l.point, l.record_id, l.is_right, l.writer_rank, l.labelled_at, l.label_source,
           CASE WHEN l.writer IN ('operator', 'git', 'session', 'code') THEN 'partial'
                WHEN l.writer = 'our_model' THEN 'own_model'
                WHEN l.writer IN ('claude', 'jev', 'silence') THEN l.writer
                ELSE 'unknown' END AS kind
      FROM decisions.labels l
     WHERE l.decided_at >= $1 AND l.point = ANY($2)
       AND (l.writer <> 'claude' OR l.whole_point)
),
settled AS (
    SELECT DISTINCT ON (record_id, kind) point, kind, is_right
      FROM labelled
     ORDER BY record_id, kind, writer_rank, labelled_at DESC, label_source
)
SELECT point, kind, count(*) AS total, count(*) FILTER (WHERE is_right) AS "right"
  FROM settled
 GROUP BY point, kind
