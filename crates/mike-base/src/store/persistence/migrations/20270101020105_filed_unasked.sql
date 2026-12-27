-- #718: what sessions write down by themselves answers questions that until now only the operator's blind
-- checks could teach. Nobody is asked, and nobody was shown an answer of mike's.
--
--   filed_as_guidance   one statement that a session added to a rule, skill, agent or memory file, while it
--                       is still there. The kind of file is the home the author chose.
--   filed_later         a lesson whose home mike had asked about, written afterwards by a session into a
--                       file of the same project. It is found by its words and must keep every command.
--   agent_description   the description of an agent, in the file of that agent.
--   logged_as_progress  the summary of a checkpoint that a session wrote on a work thread.
--   filed_apart         two topics under which one session filed a lesson each.
--   topic_taken_over    a topic whose lessons authors replaced with lessons of one other topic, until it
--                       had none left.
--
-- All of them are proxies: what authors happened to write, found by the place or the words. They train and
-- put no model in force, so whole_point is false. The rows are read again every hour, and one that no longer
-- holds is withdrawn.
SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('lesson_relate', 'home', 'filed_as_guidance', 1, 'session', 'fit',
     'The kind of file (rule, skill, agent or memory) to which a session added one statement by itself, while the statement is still there.',
     'The author files the text and is shown no answer. A placement that the operator accepted is left out. It never shows nowhere.',
     false),
    ('lesson_relate', 'home', 'filed_later', 1, 'session', 'fit',
     'The kind of file into which a session wrote the lesson that mike had asked about, afterwards and in the same project.',
     'It is found by its words, and few lessons are written down again. A session that had been given the lesson is left out.',
     false),
    ('lesson_relate', 'covered_by', 'filed_later', 1, 'session', 'fit',
     'The shown document into which a session wrote the lesson that mike had asked about, afterwards and in the same project.',
     'It shows a document only when that very file was among the shown ones. Any other file leaves the answer unknown, so it never shows none.',
     false),
    ('lesson_relate', 'persona', 'agent_description', 1, 'session', 'fit',
     'The description a session wrote for an agent, in the file of that agent.',
     'The field says who the agent is and what it does. It shows only true; filed_as_guidance shows false.',
     false),
    ('lesson_relate', 'persona', 'filed_as_guidance', 1, 'session', 'fit',
     'A statement that a session added by itself to a file of rules or a skill, which describe no agent.',
     'It shows only false; agent_description shows true. An agent file or a memory may hold either and is left out.',
     false),
    ('lesson_shape', 'lesson_*', 'filed_as_guidance', 1, 'session', 'fit',
     'A statement worded like a status that a session added by itself to a file of rules, a skill or an agent.',
     'The author wrote it down for later sessions to follow. It shows only true; logged_as_progress shows false.',
     false),
    ('lesson_shape', 'lesson_*', 'logged_as_progress', 1, 'session', 'fit',
     'The summary, worded like a status, of a checkpoint that a session wrote on a work thread.',
     'The author wrote it down as what was done. It shows only false; filed_as_guidance shows true.',
     false),
    ('topic_merge', 'candidate_*', 'filed_apart', 1, 'session', 'fit',
     'Two topics under which one session itself filed a lesson each.',
     'The author knew both names and took another one for the second lesson, but rejected nothing in words. It shows only false.',
     false),
    ('topic_merge', 'candidate_*', 'topic_taken_over', 1, 'session', 'fit',
     'A topic whose lessons authors replaced with lessons of one other topic, until it had none left.',
     'Authors named each replaced lesson themselves. It shows only true, and it is withdrawn when the topic gets a lesson again.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;
