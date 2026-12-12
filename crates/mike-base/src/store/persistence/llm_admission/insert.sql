INSERT INTO llm.call_admissions
    (attempt_uuid, limiter_scope, role, provider, session_id, actor, machine_uuid, boot_id, side_call_fallback)
VALUES ($1, $2, $3, $4, $5, $6, $7,
        (SELECT id FROM state.boots WHERE id = $8 AND machine_uuid = $7), $9)
RETURNING id
