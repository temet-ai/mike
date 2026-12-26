-- #718: two things that the author of a lesson says about it when recording it.
--
--   authored_audience  who the lesson is for: audience="any" in a <mem:update> tag, or the audience field or
--                      the last line of the text of a recorded lesson. Optional. A lesson that has it is
--                      never asked about, so mike has given no answer that the author could have seen.
--   tagged_topic       the topic in a <mem:update> tag, where the lesson went to a topic that already had
--                      lessons of other sessions. A name nobody had used says nothing about the others.
--
-- Both are about lessons that authors write. mike asks about its own, so these train and put no model in
-- force: that takes answers over the whole question.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('lesson_audience', 'audience_*', 'authored_audience', 1, 'session', 'fit',
     'Who the author of a lesson said it is for, when they recorded it.',
     'The author says it in the words of the question. Sessions of mike''s own jobs are left out.',
     false),
    ('topic_assign', 'lesson_*', 'tagged_topic', 1, 'session', 'fit',
     'The topic a session wrote in the tag that recorded the lesson, when that topic already existed.',
     'The author files the lesson. mike asks only about lessons without a topic, so it had given no answer.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;

UPDATE decisions.learning_sources
   SET observes = 'The topic somebody gave with a lesson when they recorded it, when that topic already existed. A lesson that has a topic is never asked about.'
 WHERE (point, axis, source) = ('topic_assign', 'lesson_*', 'authored_topic');
