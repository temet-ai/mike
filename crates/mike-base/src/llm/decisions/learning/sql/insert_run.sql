INSERT INTO decisions.learning_runs
       (point, variant, axis, manifest_digest, train_ids, calibration_ids, test_ids, reserved_ids,
        windows, counts, policy, metrics, decision, reason, artifact_id, compared_with,
        code_version, machine_uuid, started_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)
RETURNING id
