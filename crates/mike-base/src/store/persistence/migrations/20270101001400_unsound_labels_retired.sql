INSERT INTO decisions.label_writers (label_source, writer, whole_point)
VALUES ('session_worked_later', 'session', false)
ON CONFLICT (label_source) DO UPDATE SET writer = EXCLUDED.writer, whole_point = EXCLUDED.whole_point;

INSERT INTO decisions.retired_labels (point, label_source, reason) VALUES
    ('probe_session', 'later_operator_turns',
     'a day without a prompt counted as right; session_worked_later replaces it'),
    ('session_judge', 'session_shipped',
     'any push made a success right, and frustration_close comes from a model''s verdict')
ON CONFLICT (point, label_source) DO UPDATE SET reason = EXCLUDED.reason;
