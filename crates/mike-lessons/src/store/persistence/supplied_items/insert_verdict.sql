INSERT INTO memory.supplied_item_verdicts
       (supplied_item_id, verdict, rationale, evidence, model, input_text, question_set)
VALUES ($1, $2, $3, $4, $5, $6, $7)
ON CONFLICT (supplied_item_id) DO NOTHING
