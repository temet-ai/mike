INSERT INTO memory.supplied_item_verdicts AS v
       (supplied_item_id, verdict, rationale, evidence, model, input_text, question_set,
        decision_attempt)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
ON CONFLICT (supplied_item_id) DO UPDATE SET
    verdict = EXCLUDED.verdict, rationale = EXCLUDED.rationale,
    evidence = EXCLUDED.evidence, model = EXCLUDED.model,
    input_text = EXCLUDED.input_text, question_set = EXCLUDED.question_set,
    decision_attempt = EXCLUDED.decision_attempt,
    judged_at = now()
WHERE v.hand_verdict IS NULL
