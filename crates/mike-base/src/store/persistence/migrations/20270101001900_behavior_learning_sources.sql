-- Two kinds of labels are left out, because nothing proves who gave them: a reaction clicked on the review
-- page while a suggestion could be seen, and the kind of an ask that is marked as the operator's.
INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason)
VALUES
    ('probe_session', 'session_*', 'session_commit', 1, 'git', 'fit',
     'A commit that a tool call, a shell or a seat trailer credits to the session, after the decision. mike''s answer does not decide whether a session commits.',
     'A session that commits did real work.'),
    ('probe_session', 'session_*', 'third_operator_prompt', 1, 'session', 'fit',
     'A third prompt the operator typed in the session after the decision. The operator does not see the decision.',
     'Somebody who comes back a third time is working in it.'),
    ('probe_session', 'session_*', 'declared_test_launch', 1, 'code', 'review',
     'The job or run name that the launcher put in its own header says check, drill, probe or test. It is set before the session starts. The name is not among the features.',
     'The launcher that names the test is also among the features, so a fit would learn how the label was found.'),
    ('directive', 'unit_*', 'operator_restated', 1, 'operator', 'fit',
     'A later message the operator typed says what an earlier instruction in the same session meant. It is another sentence than the one that is judged.',
     'The operator is the only one who can say what was meant.'),
    ('diagnostic_phrase', 'match_*', 'operator_called_excuse', 1, 'operator', 'fit',
     'The next message the operator typed calls the reply an excuse, and the reply has exactly one finding.',
     'With one finding in the reply it is clear which words are meant.'),
    ('label_prelabel', 'turn_*', 'operator_blind', 1, 'operator', 'review',
     'A reaction label clicked on the review page for a turn whose suggestion the server never sent.',
     'The page cannot prove who clicked. Blind checks can.'),
    ('session_judge', 'outcome', 'own_issue_landed', 1, 'git', 'review',
     'A session that was asked for one issue committed on that issue''s branch and then merged or pushed it to the main branch itself.',
     'The commits that make the label are also among the features. It says nothing about sessions that did not land.'),
    ('probe_session', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.'),
    ('directive', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.'),
    ('prod_detect', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.'),
    ('diagnostic_phrase', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.'),
    ('weasel_after', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.'),
    ('label_prelabel', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.'),
    ('session_judge', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers both right and wrong answers, with the chance of the draw recorded.')
ON CONFLICT DO NOTHING;

INSERT INTO decisions.learning_policies (point, axis, error_costs)
VALUES
    ('probe_session', 'session_*', '{"false": 5}'),
    ('directive', 'unit_*', '{"forbids": 10, "neither": 5}'),
    ('prod_detect', 'only_nudge', '{"false": 5}'),
    ('diagnostic_phrase', 'match_*', '{"true": 2}'),
    ('session_judge', 'outcome', '{"failure": 5, "partial": 3}')
ON CONFLICT DO NOTHING;
