-- #718: which receipts may teach the supply verdict.
INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason) VALUES
    ('supply_verdict', 'situation_met', 'lesson_applied', 1, 'session', 'fit',
     'Whether what a lesson is about came up before the operator''s next message: the session ran the command it names or came to its one moment, or that moment was in no prompt and no tool call.',
     'The calls were made by the session, not by mike or the verdict model. Only lessons whose text could have shown either answer are read, so the answer cannot be told from the kind of lesson.'),
    ('supply_verdict', 'acted_on_memory', 'lesson_action', 1, 'session', 'test_only',
     'Whether the main session ran the command or tool a lesson orders, or one it bans outright, after the lesson arrived.',
     'The calls were made by the session. Test only: a kept order can be seen and a broken one hardly ever, so a fit would learn one answer.'),
    ('supply_verdict', '*', 'blind_check', 1, 'operator', 'fit',
     'The operator''s answer to a drawn question, given without seeing mike''s.', 'He answers the question itself.')
ON CONFLICT (point, axis, source) DO UPDATE
   SET version = EXCLUDED.version, writer = EXCLUDED.writer, role = EXCLUDED.role,
       observes = EXCLUDED.observes, reason = EXCLUDED.reason;
