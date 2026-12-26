-- The question reviewed, named as the capture tables name it. A record from before them names itself.
SELECT r.point, decisions.learning_axis($2) AS axis,
       coalesce(i.item_key, 'record:' || r.id || '/' || $2) AS item_key,
       r.questions -> $2 AS question
  FROM decisions.records r
  LEFT JOIN decisions.attempts a ON a.record_id = r.id
  LEFT JOIN decisions.items i ON i.opportunity_id = a.opportunity_id AND i.question_key = $2
 WHERE r.id = $1
