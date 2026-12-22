-- #695: validate the constraints the two previous migrations added NOT VALID.
SET LOCAL lock_timeout = '2s';

ALTER TABLE session_judges.verdicts VALIDATE CONSTRAINT verdicts_end_label_check;
ALTER TABLE session_judges.verdicts VALIDATE CONSTRAINT verdicts_end_rule_check;
ALTER TABLE eval.session_end_run_items VALIDATE CONSTRAINT session_end_run_items_label_check;
ALTER TABLE eval.session_end_run_items VALIDATE CONSTRAINT session_end_run_items_rule_fired_check;
