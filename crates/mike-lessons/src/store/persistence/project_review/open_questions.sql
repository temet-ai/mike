SELECT q.id, q.lesson_id, q.question, q.waits_for, q.evidence, q.last_shown_by,
       coalesce(nullif(p.display_name, ''), p.project_path) AS source_project
  FROM state.project_review_questions q
  JOIN memory.lessons l ON l.id = q.lesson_id AND l.archived_at IS NULL AND l.retired_at IS NULL
  LEFT JOIN state.project_work w ON w.id = q.source_work_id
  LEFT JOIN projects.projects p ON p.id = w.project_id
 WHERE q.project_work_id = $1 AND q.closed_by IS NULL AND q.closed_reason IS NULL
 ORDER BY q.id
