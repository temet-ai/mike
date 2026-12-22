INSERT INTO wright.provider_threads
       (finding_id, purpose, machine_uuid, session_uuid, program, model, context_tokens, total_usd,
        sha256, last_request_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
ON CONFLICT (finding_id) DO NOTHING
