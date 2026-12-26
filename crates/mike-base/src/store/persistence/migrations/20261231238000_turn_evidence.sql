-- What may teach the turn judge and the correction classifier (#719).

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason)
VALUES
    ('turn_judge', 'shipment_happened', 'turn_receipts_v1', 1, 'code', 'fit',
     'The turn''s own tool calls: a commit, push, pull request, merge, release or deploy that ran and succeeded, or a commit that names the call. No only where every call of the turn is known to ship nothing.',
     'The calls were made before the judge was asked and the judge never writes them. It labels whether something shipped, not whether the text says so.'),
    ('turn_judge', 'check_happened', 'turn_receipts_v1', 1, 'code', 'fit',
     'The turn''s own tool calls: a test, build, lint or gate that ran and returned. No only where every call of the turn is known to check nothing.',
     'The calls were made before the judge was asked and the judge never writes them. It labels whether a check ran, not whether the text claims one.'),
    ('turn_judge', 'reaction', 'blind_check', 1, 'operator', 'fit',
     'The operator''s own words or pick in a session, asked which reaction the message shows without being told what mike answered.',
     'The answer is read from the captured session, which no program drives. mike''s answer is not shown.'),
    ('turn_judge', 'finds_fault', 'blind_check', 1, 'operator', 'fit',
     'The operator''s own words or pick in a session, asked whether the message finds fault without being told what mike answered.',
     'The answer is read from the captured session, which no program drives. mike''s answer is not shown.'),
    ('turn_judge', 'delivery', 'blind_check', 1, 'operator', 'fit',
     'The operator''s own words or pick in a session, asked how much of the ask was done without being told what mike answered.',
     'The answer is read from the captured session, which no program drives. mike''s answer is not shown.'),
    ('turn_judge', 'shipped_irreversibly', 'blind_check', 1, 'operator', 'fit',
     'The operator''s own words or pick in a session, asked whether the text claims a shipment without being told what mike answered.',
     'The answer is read from the captured session, which no program drives. mike''s answer is not shown.'),
    ('turn_judge', 'backed_by_a_check', 'blind_check', 1, 'operator', 'fit',
     'The operator''s own words or pick in a session, asked whether the text claims a check without being told what mike answered.',
     'The answer is read from the captured session, which no program drives. mike''s answer is not shown.'),
    ('correction_classifier', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s own words or pick in a session about one message, asked without being told what mike answered.',
     'The answer is read from the captured session, which no program drives. mike''s answer is not shown.')
ON CONFLICT (point, axis, source) DO NOTHING;

INSERT INTO decisions.learning_policies (point, axis, protected, error_costs)
VALUES
    ('turn_judge', 'shipment_happened', ARRAY['false'], '{"false": 3}'),
    ('turn_judge', 'check_happened', ARRAY['false'], '{"false": 3}')
ON CONFLICT (point, axis) DO NOTHING;
