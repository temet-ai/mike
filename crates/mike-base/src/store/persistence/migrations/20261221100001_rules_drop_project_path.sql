-- Project state, stage C (#664): rules.rules is keyed by project_id alone; a rule with no
-- project_id is global. The reconcile trigger and the path column go.
SET LOCAL lock_timeout = '5s';
DROP TRIGGER IF EXISTS trg_rules_reconcile_scope ON rules.rules;
ALTER TABLE rules.rules DROP COLUMN IF EXISTS project_path;
