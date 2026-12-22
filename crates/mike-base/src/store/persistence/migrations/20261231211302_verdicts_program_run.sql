-- #695: the session judge labels a session a program started program_run by rule program-v1.
SET LOCAL lock_timeout = '2s';

ALTER TABLE session_judges.verdicts DROP CONSTRAINT IF EXISTS verdicts_end_label_check;
ALTER TABLE session_judges.verdicts ADD CONSTRAINT verdicts_end_label_check
    CHECK (end_label IS NULL OR end_label IN
           ('done', 'closed_in_frustration', 'cut_off_neutral', 'fleet_seat', 'program_run',
            'unclear')) NOT VALID;

ALTER TABLE session_judges.verdicts DROP CONSTRAINT IF EXISTS verdicts_end_rule_check;
ALTER TABLE session_judges.verdicts ADD CONSTRAINT verdicts_end_rule_check
    CHECK ((end_rule IS NULL OR end_rule IN ('fleet-seat-v1', 'done-v1', 'program-v1'))
           AND (end_rule IS NULL OR end_source = 'deterministic')
           AND (end_source IS DISTINCT FROM 'deterministic' OR end_rule IS NOT NULL)) NOT VALID;
