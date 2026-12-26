WITH given AS MATERIALIZED (
    SELECT *
      FROM jsonb_to_recordset($2::jsonb) AS g(
           point text, variant text, axis text, artifact_id bigint, status text, error text)
), stopped AS (
    UPDATE decisions.learning_loads l
       SET artifact_id = NULL, status = 'stopped', error = NULL, loaded_at = now()
     WHERE l.machine_uuid = $1
       AND l.status <> 'stopped'
       AND NOT EXISTS (SELECT 1 FROM given g
                        WHERE (g.point, g.variant, g.axis) = (l.point, l.variant, l.axis))
)
INSERT INTO decisions.learning_loads AS l
       (machine_uuid, point, variant, axis, artifact_id, status, error)
SELECT $1, point, variant, axis, artifact_id, status, error FROM given
ON CONFLICT (machine_uuid, point, variant, axis) DO UPDATE
   SET artifact_id = EXCLUDED.artifact_id, status = EXCLUDED.status,
       error = EXCLUDED.error, loaded_at = now()
 WHERE (l.artifact_id, l.status, l.error)
       IS DISTINCT FROM (EXCLUDED.artifact_id, EXCLUDED.status, EXCLUDED.error)
