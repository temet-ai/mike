INSERT INTO wright.check_runs (check_name, source, cadence, started_at, outcome, findings, error, machine_uuid, boot_id)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
RETURNING id
