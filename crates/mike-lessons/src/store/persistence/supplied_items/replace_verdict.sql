UPDATE memory.supplied_item_verdicts
   SET verdict = $2, rationale = $3, evidence = $4, model = $5, input_text = $6,
       question_set = $7, judged_at = now()
 WHERE supplied_item_id = $1
   AND hand_verdict IS NULL
   AND question_set IS NOT NULL
