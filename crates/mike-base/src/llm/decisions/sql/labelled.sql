SELECT DISTINCT ON (r.id)
       r.point AS "point!",
       (r.composed -> 'verdict' ->> 'score')::float8 AS "score?",
       r.applied AS "applied?",
       o.is_right AS "is_right!"
  FROM decisions.records r
  JOIN decisions.labels o ON o.record_id = r.id AND o.whole_point AND o.writer <> 'our_model'
 WHERE r.created_at >= $1 AND r.mode IN ('on', 'shadow', 'replay')
   AND NOT EXISTS (SELECT 1 FROM sessions.sessions s
                    WHERE s.id = r.session_id
                      AND sessions.is_driven_by_a_program(s.launcher, s.cwd))
 ORDER BY r.id, o.writer_rank, o.labelled_at DESC, o.label_source
