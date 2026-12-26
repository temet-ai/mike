-- #718: when an author records a lesson and names the one that it replaces, that also answers how the new
-- lesson relates to the stored one, which mike asks at lesson_relate when it writes a lesson of its own:
-- update, the new text should win. mike had not judged the pair, and the author was shown no answer.
--
-- It can only ever show update, and it is about lessons that authors wrote and not about mike's proposals.
-- So it trains, and no model goes in force on it: that takes answers over the whole question.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('lesson_relate', 'relation_*', 'declared_replacement', 1, 'session', 'fit',
     'The one lesson that the author of a new one said it replaces, when they recorded it. mike compares the two only later.',
     'The author says that the new text should win. It shows replacements only. A lesson that names two may join them and is left out.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;
