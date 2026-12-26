WITH started AS (
    INSERT INTO workspace.change_author_history (machine_uuid, before_id)
    SELECT m.machine_uuid, newest.id
      FROM projects.machines m
     CROSS JOIN (SELECT coalesce(max(id), 0) + 1 AS id FROM workspace.change_events) newest
     WHERE m.machine_uuid = $1
    ON CONFLICT (machine_uuid) DO NOTHING
    RETURNING before_id
)
SELECT before_id FROM started
 UNION ALL
SELECT before_id FROM workspace.change_author_history WHERE machine_uuid = $1 AND done_at IS NULL
 LIMIT 1
