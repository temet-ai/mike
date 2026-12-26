SELECT a.record_id, i.question_key, i.item_key
  FROM decisions.attempts a
  JOIN decisions.items i ON i.opportunity_id = a.opportunity_id
 WHERE a.record_id = ANY ($1)
