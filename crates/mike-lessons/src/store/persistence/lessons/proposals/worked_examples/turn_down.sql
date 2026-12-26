WITH job AS (
    INSERT INTO memory.lesson_proposal_jobs AS j
           (candidate, proposed, "similar", model, cost_usd, generation_id, status,
            worked_turn_id, worked_kind)
    VALUES ($1::jsonb, '{}', '[]', $2::text, $3::float8, $4::text, 'rejected', $5::bigint, $6::text)
        ON CONFLICT (worked_turn_id, worked_kind) DO UPDATE
           SET status = 'rejected', proposed = '{}', updated_at = now()
         WHERE j.status = 'awaiting_embedding'
    RETURNING j.id
)
INSERT INTO memory.lesson_proposal_evidence
       (operator_turn_id, model, cost_usd, generation_id, reason,
        worked_turn_id, worked_kind, worked_request_ids, worked_independent)
SELECT $5::bigint, $2::text, $3::float8, $4::text, $7::text, $5::bigint, $6::text, $8::bigint[], false
  FROM job
    ON CONFLICT (worked_turn_id, worked_kind) DO NOTHING
