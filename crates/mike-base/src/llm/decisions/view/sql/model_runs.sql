SELECT r.id, r.name, r.went, r.why, r.examples, r.scores, r.questions, r.started_at, r.finished_at,
       m.name AS machine
  FROM decisions.model_runs r
  LEFT JOIN projects.machines m ON m.machine_uuid = r.machine_uuid
 ORDER BY r.id DESC
 LIMIT $1
