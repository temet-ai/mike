-- #695: a session-end eval run records program-v1 when it fires, and the operator can label an
-- ending turn program_run.
SET LOCAL lock_timeout = '2s';

ALTER TABLE eval.session_end_run_items DROP CONSTRAINT IF EXISTS session_end_run_items_label_check;
ALTER TABLE eval.session_end_run_items ADD CONSTRAINT session_end_run_items_label_check
    CHECK (label IN ('done', 'closed_in_frustration', 'cut_off_neutral', 'fleet_seat',
                     'program_run', 'unclear')) NOT VALID;

ALTER TABLE eval.session_end_run_items
    DROP CONSTRAINT IF EXISTS session_end_run_items_rule_fired_check;
ALTER TABLE eval.session_end_run_items ADD CONSTRAINT session_end_run_items_rule_fired_check
    CHECK (rule_fired IS NULL OR rule_fired IN ('fleet-seat-v1', 'done-v1', 'program-v1')) NOT VALID;

INSERT INTO eval.axis_labels (axis, label, subject_kinds, sort_order, description) VALUES
    ('session_end', 'program_run', '{session_end}', 6,
     'A session a program started for a set job, with no operator typing in it: judged on its outcome, not on how the operator took it.')
ON CONFLICT (axis, label) DO NOTHING;

INSERT INTO eval.class_map
    (production_axis, production_class, label_axis, label_value, replied_counts_as_negative)
VALUES ('session_end', 'program_run', 'session_end', 'program_run', false)
ON CONFLICT (production_axis, production_class) DO NOTHING;
