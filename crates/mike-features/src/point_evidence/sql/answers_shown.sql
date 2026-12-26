INSERT INTO decisions.answers_shown (item_id)
SELECT DISTINCT i.id
  FROM decisions.attempts t
  JOIN decisions.items i ON i.opportunity_id = t.opportunity_id
 WHERE t.record_id = ANY($1) OR t.reused_record_id = ANY($1)
ON CONFLICT (item_id) DO NOTHING
