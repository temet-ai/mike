-- #718: the question whether a lesson is about a tool step (lesson_step_v1) can learn from what the
-- session did after the lesson arrived. It is a question of its own: a prompt's lessons are asked about
-- under lesson_supply_v5 and chosen by a fit of their own (memory.lesson_selection_fits).
--
-- A receipt exists only for a lesson that went out. A lesson held at a step has none, so receipts show
-- the wrong sends and never a wrong hold. They train, and no model goes in force on them. Only a blind
-- check that was drawn at random stands for every step.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('lesson_supply', 'step_*', 'lesson_step_receipt', 1, 'session', 'fit',
     'After a tool step the lesson went out with the agent''s next request, and from there on its command or its moment came up (true), or in the whole window its moment came up nowhere (false).',
     'Read from the session''s own tool calls in decisions.lesson_receipts. The supply, the attempt that sent it and the revision of the lesson are matched by id. A held lesson has no row.',
     false),
    ('lesson_supply', 'step_*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed, or a question he answered, after a decision was drawn and shown without mike''s answer.',
     'Sent and held lessons are drawn alike, so it is the only source that also shows a wrong hold.',
     true),
    ('lesson_supply', 'step_*', 'blind_check_hard', 1, 'operator', 'fit',
     'The same for a decision drawn from uncertain cases.',
     'Drawn from uncertain cases, so it does not stand for every step.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;

-- 0.5 is ABOUT_IT_FROM in reminders/supply_floor/step.rs. A step passes only once: a lesson for the moment
-- before a push is of no use after it. So missing one that applies costs more than sending one too many.
INSERT INTO decisions.learning_policies (point, axis, protected, error_costs, cutoffs) VALUES
    ('lesson_supply', 'step_*', ARRAY['true'], '{"true": 2}', '{"true": 0.5, "false": 0.5}')
ON CONFLICT (point, axis) DO UPDATE
   SET protected = EXCLUDED.protected, error_costs = EXCLUDED.error_costs, cutoffs = EXCLUDED.cutoffs;
