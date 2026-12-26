INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason)
SELECT asked.point, '*', 'blind_check', 1, 'operator', 'fit',
       'Words the operator typed after a decision was drawn and shown without mike''s answer.',
       'It covers both right and wrong answers, with the chance of the draw recorded.'
  FROM unnest(ARRAY['blocked_dialog', 'thread_status', 'project_merge']) AS asked(point)
ON CONFLICT DO NOTHING;
