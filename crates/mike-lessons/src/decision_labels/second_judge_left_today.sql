-- What the worker may still ask today at a point ($1), of its allowance ($3). Answers a person asked
-- for with `mike second-answers` do not use it up.
SELECT greatest($3::bigint - count(*), 0) AS "left!"
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id
 WHERE o.labelled_at >= now() - interval '24 hours'
   AND o.label_source = $2
   AND r.point = $1
   AND NOT jsonb_exists(o.evidence, 'on_request')
