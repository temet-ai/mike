-- #718: lesson_relate covered_by asks which shown document already covers a lesson, or "none". It had no row
-- (20270101011400), because its items carried no numbers: an option could not hold the slash of a path. Each
-- shown document and "none" now have numbers of their own, so the question can learn.
--
-- The caller takes the answer at any chance, as it does for home, so every cut-off is 0. A document that was not
-- shown counts as none, in replay as live: crates/mike-lessons/src/lesson_evidence/replayed.rs.
--
-- A wrong document costs more than a missed one: with home "nowhere" the lesson is put away as covered. Both kinds of
-- answer are protected all the same. A fit that says none to everything would otherwise pass where few lessons
-- are covered. "an option" stands for any document (learning/case.rs).
--
-- Only the operator's blind checks teach it. A placement review settles the home and nothing else.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_policies AS held (point, axis, protected, error_costs, cutoffs) VALUES
    ('lesson_relate', 'covered_by', ARRAY['none', 'an option'], '{"none": 2}', '{"*": 0}')
ON CONFLICT (point, axis) DO UPDATE SET cutoffs = EXCLUDED.cutoffs WHERE held.cutoffs IS NULL;
