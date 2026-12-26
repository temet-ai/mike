SELECT DISTINCT ON (r.id)
       r.point AS "point!",
       (r.composed -> 'verdict' ->> 'score')::float8 AS "score?",
       r.applied AS "applied?",
       o.is_right AS "is_right!"
  FROM decisions.records r
  JOIN decisions.labels o ON o.record_id = r.id AND o.whole_point AND o.writer NOT IN ('our_model', 'unknown')
 WHERE r.created_at >= $1 AND r.mode IN ('on', 'shadow')
 ORDER BY r.id, o.writer_rank, o.labelled_at DESC, o.label_source
