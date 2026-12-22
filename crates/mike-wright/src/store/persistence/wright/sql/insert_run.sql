INSERT INTO wright.check_runs (check_name, source, cadence, started_at, outcome, findings, error,
                               machine_uuid, boot_id, subject, woken_by, woken_at)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
RETURNING id
