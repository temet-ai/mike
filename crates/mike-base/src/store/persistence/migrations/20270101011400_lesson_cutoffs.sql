-- #718: from which chance the lesson questions act on an answer, as 20270101010100 has it for the others.
-- Without a row no fitted model may answer them. The values are the callers' own constants:
-- crates/mike-lessons/src/lesson_evidence/replayed_tests.rs puts each caller's reading beside its row.
--
-- No row on purpose: lesson_relate covered_by, whose items carry no numbers to fit, and proposal_order and
-- topic_merge, whose callers compare the chances of several answers.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies AS held (point, axis, cutoffs) VALUES
    ('recall_topic', 'typed_*', '{"none": 0, "*": 0.6}'),
    ('lesson_audience', 'audience_*', '{"operator": 0, "any": 0.6}'),
    ('lesson_shape', 'lesson_*', '{"true": 0.7, "false": 0.7}'),
    ('lesson_relate', 'relation_*', '{"store": 0, "contradicts": 0, "*": 0.6}'),
    ('lesson_relate', 'home', '{"*": 0}'),
    ('lesson_relate', 'persona', '{"true": 0.5, "false": 0.5}'),
    ('lesson_relation', 'cites', '{"true": 0.7, "false": 0.3}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs WHERE held.cutoffs IS NULL;
