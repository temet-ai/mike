SELECT u.machine_uuid AS "machine_uuid!",
       m.name AS "name?",
       COALESCE(b.stale, false) AS "down!"
  FROM unnest($1::uuid[]) AS u(machine_uuid)
  LEFT JOIN projects.machines m ON m.machine_uuid = u.machine_uuid
  LEFT JOIN state.machine_beat b ON b.machine_uuid = u.machine_uuid
