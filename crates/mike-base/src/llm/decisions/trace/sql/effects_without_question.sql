SELECT count(*)
  FROM jsonb_to_recordset($1) AS e(attempt_id uuid, question_key text)
  LEFT JOIN decisions.attempts t ON t.id = e.attempt_id
  LEFT JOIN decisions.items i
         ON i.opportunity_id = t.opportunity_id AND i.question_key = e.question_key
 WHERE t.id IS NULL OR (e.question_key IS NOT NULL AND i.id IS NULL)
