-- A random pick from the last day, so the sample stands for the point's calls and not for its
-- busiest hour. $3 is the day's allowance, $4 what one pass may take of it.
WITH left_today AS (
    SELECT greatest($3::bigint - count(*), 0) AS n
      FROM decisions.outcomes o
      JOIN decisions.records r ON r.id = o.record_id
     WHERE o.labelled_at >= now() - interval '24 hours'
       AND o.label_source = $2
       AND r.point = $1
)
SELECT r.id AS "id!", r.state AS "state!", r.questions AS "questions!", r.answers AS "answers!",
       r.thresholds AS "thresholds!"
  FROM decisions.records r
 WHERE r.id IN (
       SELECT c.id
         FROM decisions.records c
        WHERE c.point = $1
          AND c.created_at >= now() - interval '24 hours'
          AND c.mode = 'on'
          AND c.outcome = 'ok'
          AND c.question_refusals = 0
          AND c.answers IS NOT NULL
          AND NOT EXISTS (SELECT 1 FROM decisions.outcomes o
                           WHERE o.record_id = c.id AND o.label_source = $2)
        ORDER BY random()
        LIMIT (SELECT least(n, $4::bigint) FROM left_today))
