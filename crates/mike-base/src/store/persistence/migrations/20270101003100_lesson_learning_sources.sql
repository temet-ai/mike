-- Which reviews and events may teach the eight lesson points, and what a wrong answer costs there.
-- What somebody clicked in the web app is kept for review only: an agent can open the page as well, so a
-- click does not prove who decided. The operator's typed words in a blind check do.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason) VALUES
    ('topic_assign', 'lesson_*', 'authored_topic', 1, 'session', 'fit',
     'The topic somebody gave with a lesson when they recorded it. A lesson that has a topic is never asked about.',
     'The author says what the lesson is about.'),
    ('topic_assign', 'lesson_*', 'operator_topic', 1, 'operator', 'review',
     'The topic the operator set or changed in the web app.',
     'He says where it belongs. The page shows the topic, not how sure mike was.'),
    ('topic_merge', 'candidate_*', 'operator_topics', 1, 'operator', 'review',
     'A merge the operator confirmed, undid or refused.',
     'An automatic merge nobody touched settles nothing and is no row.'),
    ('lesson_relation', 'relation', 'declared_replacement', 1, 'session', 'fit',
     'The lesson that the author of a new one said it replaces, when they recorded it. mike compares the two only later.',
     'The author says what the new lesson does to the old one. It shows replacements only, never the other kinds.'),
    ('lesson_relation', '*', 'operator_relation', 1, 'operator', 'review',
     'A relation the operator confirmed, or rejected with the right kind, in the web app.',
     'A rejection without the right kind only rules one kind out and is no example.'),
    ('lesson_relate', 'home', 'operator_placement', 1, 'operator', 'review',
     'A proposed rule or agent text the operator accepted.',
     'It settles where the lesson belongs and nothing else about it.'),
    ('lesson_relate', '*', 'operator_restored', 1, 'operator', 'review',
     'A proposal that was skipped or called covered and that the operator restored.',
     'It rules one answer out. It becomes an example only where that settles the question.'),
    ('proposal_order', '*', 'operator_decision', 1, 'operator', 'review',
     'What the operator decided on a proposal that a list had shown without a guess beside it.',
     'Decisions made beside a guess are kept as assisted, and those on proposals no list had shown as partial. Neither is used.'),
    ('lesson_shape', 'lesson_*', 'operator_lesson_review', 1, 'operator', 'review',
     'A lesson the operator approved unchanged, rejected as only a status, or restored after it was archived as no lesson.',
     'He read the text and said whether it is a rule.'),
    ('lesson_audience', 'audience_*', 'operator_audience', 1, 'operator', 'review',
     'The audience the operator set in the web app.',
     'He says who a lesson is for.'),
    ('lesson_audience', 'audience_*', 'used_unattended', 1, 'session', 'review',
     'A receipt that a session nobody attends followed the lesson.',
     'It can only ever show that a lesson fits such sessions, and only lessons that were let through can show it.'),
    ('recall_topic', 'typed_*', 'recall_retry', 1, 'session', 'fit',
     'The session recalled one of the topics it was told about, within ten minutes of asking for a name that has no lessons.',
     'It says which topic was meant. A session that asks no further settles nothing.'),
    ('topic_assign', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('topic_merge', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('lesson_relation', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('lesson_relate', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('lesson_shape', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('lesson_audience', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('recall_topic', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.'),
    ('proposal_order', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.')
ON CONFLICT (point, axis, source) DO NOTHING;

INSERT INTO decisions.learning_policies (point, axis, min_gain, protected, error_costs) VALUES
    ('topic_assign', 'lesson_*', 0.02, NULL, '{}'),
    ('topic_merge', 'candidate_*', 0.02, '{false}', '{"false": 5}'),
    ('lesson_relation', 'relation', 0.02, '{contradicts,unrelated}', '{"unrelated": 3, "contradicts": 3}'),
    ('lesson_relate', 'relation_*', 0.02, '{store,contradicts}', '{"store": 5, "contradicts": 3}'),
    ('lesson_relate', 'home', 0.02, '{memory}', '{"memory": 2}'),
    ('lesson_shape', 'lesson_*', 0.02, '{true}', '{"true": 5}'),
    ('lesson_audience', 'audience_*', 0.02, '{operator}', '{"operator": 5}'),
    ('recall_topic', 'typed_*', 0.02, '{none}', '{"none": 2}'),
    ('proposal_order', '*', 0.02, NULL, '{}')
ON CONFLICT (point, axis) DO NOTHING;

UPDATE decisions.label_writers SET whole_point = false WHERE label_source = 'placement_review';
