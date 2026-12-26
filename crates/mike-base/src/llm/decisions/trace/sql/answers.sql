INSERT INTO decisions.attempt_answers
       (attempt_id, item_id, opportunity_id, method, decides, artifact_id, digest, answer, probability, shares,
        set_aside_by)
SELECT t.id, i.id, t.opportunity_id, w.method, w.decides, w.artifact_id, w.digest, w.answer, w.probability,
       nullif(w.shares, 'null'::jsonb), w.set_aside_by
  FROM jsonb_to_recordset($1) AS e(attempt jsonb)
  JOIN decisions.attempts t ON t.id = (e.attempt ->> 'id')::uuid
 CROSS JOIN LATERAL jsonb_to_recordset(e.attempt -> 'answers') AS w(
       question_key text, method text, decides boolean, artifact_id bigint, digest text,
       answer text, probability double precision, shares jsonb, set_aside_by text)
  JOIN decisions.items i
    ON i.opportunity_id = t.opportunity_id AND i.question_key = w.question_key
 WHERE jsonb_typeof(e.attempt) = 'object'
ON CONFLICT DO NOTHING
