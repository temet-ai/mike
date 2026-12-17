SELECT c.id AS checkpoint_id, c.version, c.body -> 'findings' AS findings,
       coalesce(nullif(p.display_name, ''), p.project_path) AS project
  FROM state.project_review_carries r
  JOIN state.actor_checkpoints c ON c.id = r.checkpoint_id
  JOIN state.project_work w ON w.id = c.project_work_id
  JOIN projects.projects p ON p.id = w.project_id
 WHERE r.project_work_id = $1 AND r.accepted_by IS NULL
 ORDER BY c.created_at, c.id
