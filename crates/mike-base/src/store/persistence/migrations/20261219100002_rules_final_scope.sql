-- Project state, stage B (#663): the final reconciliation of rules.rules before stage B stops
-- reading project_path. Rules on a merged-away project move to the live target; rules with a
-- path and no id are resolved again; what still names no project is copied into
-- projects.retired_scoped_rows and soft-deleted. Global rules (no path, no id) are untouched.
SET LOCAL lock_timeout = '5s';
SET LOCAL mike.scope_writer = 'migration';

UPDATE rules.rules r
   SET project_id = p.merged_into_id
  FROM projects.projects p
 WHERE p.id = r.project_id AND p.merged_into_id IS NOT NULL;

UPDATE rules.rules
   SET project_id = projects.resolve_scope_path(project_path)
 WHERE project_path IS NOT NULL AND project_id IS NULL;

INSERT INTO projects.retired_scoped_rows (table_name, row_key, row, reason)
SELECT 'rules.rules', r.uuid::text, to_jsonb(r), projects.scope_path_reason(r.project_path)
  FROM rules.rules r
 WHERE r.project_path IS NOT NULL AND r.project_id IS NULL
ON CONFLICT (table_name, row_key) DO NOTHING;

UPDATE rules.rules
   SET deleted_at = COALESCE(deleted_at, now()), enabled = false
 WHERE project_path IS NOT NULL AND project_id IS NULL
   AND (deleted_at IS NULL OR enabled);
