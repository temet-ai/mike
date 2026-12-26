SELECT l.point, coalesce(m.name, 'not recorded') AS machine, l.variant, l.axis, l.artifact_id,
       a.digest, l.status, l.error, l.loaded_at AS at
  FROM decisions.learning_loads l
  LEFT JOIN decisions.learning_artifacts a ON a.id = l.artifact_id
  LEFT JOIN projects.machines m USING (machine_uuid)
 WHERE l.point = ANY($1)
 ORDER BY 1, 2, l.variant, l.axis
