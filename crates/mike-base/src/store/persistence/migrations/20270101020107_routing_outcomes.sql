UPDATE decisions.learning_sources
   SET version = 2,
       observes = 'Every line a change added, in the text that one session''s command wrote to exactly that file. The command succeeded, and no other session''s command held any of the lines.',
       reason = 'The command is the write itself. One that only reads or quotes the text, writes another file, leaves its target open, failed, or holds part of the lines counts for nothing. It covers only files whose content stood in a command.'
 WHERE point = 'change_author' AND axis = 'who' AND source = 'shell_text';

UPDATE decisions.learning_sources
   SET version = 2,
       observes = 'The operator''s own message tells the session to use one skill: by its command, or by its name together with the word skill. The name is taken out of the message before the numbers are worked out. It counts whether or not the session then loaded the skill.',
       reason = 'He said which skill he wants. A message that only holds the word, speaks about the skill, asks about it, refuses it or names two counts for nothing.'
 WHERE point = 'skill_trigger' AND axis = '*' AND source = 'skill_named';

UPDATE decisions.learning_sources
   SET version = 2,
       role = 'fit',
       whole_point = false,
       reason = 'The launcher itself says that the session is a test. The launcher and the name it gave are left out of the numbers and of the text, so a fit cannot learn how the label was found. All sessions of one job are one group.'
 WHERE point = 'probe_session' AND axis = 'session_*' AND source = 'declared_test_launch';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason) VALUES
    ('change_author', 'who', 'late_text', 1, 'session', 'fit',
     'A write that turns the old file into the new one, worked out once mike was asked and every record was in: consecutive edits of one session, or a command that wrote every added line to that file. It is put beside the answer mike gave to that very question.',
     'The successful write itself names its session. A writer that was not among the sessions offered makes "none of them" right. It covers only changes whose write can be read in full.'),
    ('blocked_dialog', 'which', 'hidden_signature', 1, 'code', 'fit',
     'A screen that a sentence of Claude Code''s own names. Every line with such a sentence is taken out before the screen is kept and its numbers are worked out.',
     'The program itself says which dialog it shows. It teaches the names from the rest of the screen, for the day the sentence changes. It says nothing about screens without a known dialog.'),
    ('change_author', 'who', 'others_did_not', 1, 'session', 'fit',
     'One edit in eight that explains the whole change by itself while other sessions were at work in the folder. The question is put about those others only.',
     'The old file and the edit give the new file exactly, so none of the others wrote it. The edit is not shown, neither in the text nor in the numbers. The one in eight is drawn by the number of the change.')
ON CONFLICT (point, axis, source) DO UPDATE
   SET version = EXCLUDED.version, writer = EXCLUDED.writer, role = EXCLUDED.role,
       observes = EXCLUDED.observes, reason = EXCLUDED.reason, whole_point = false;

UPDATE workspace.change_author_history
   SET before_id = (SELECT coalesce(max(id), 0) + 1 FROM workspace.change_events),
       done_at = NULL;
