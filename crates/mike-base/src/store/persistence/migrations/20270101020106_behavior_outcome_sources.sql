-- #718: what later messages and events of a session show about six decision points, so that nobody has to
-- sit down and label them.
--
-- Every source here trains a model and puts none in force (whole_point is false). The cases are those that a
-- later message or event happened to settle. They are not a fair sample of the cases that mike is asked about.
--
--   session_judge      its own background task woke the session up again: it was in progress.
--                      The operator came back and said how the work turned out, or gave a score.
--   prod_detect        The operator said later what an earlier message had meant.
--   label_prelabel     The operator's reply gave an order or found a fault, and that turn did the same thing.
--   diagnostic_phrase, weasel_after
--                      The task had already left that thing out: not an excuse. The operator then asked for
--                      the very thing that was put off: an excuse.
--
-- operator_called_excuse and operator_restated become version 2. Version 1 took "that wasn't an excuse" for
-- an excuse and "I said merge after the checks" for permission, and it picked the newest instruction where
-- several could have been meant. No example of version 1 counts any more.
SET LOCAL lock_timeout = '5s';

UPDATE decisions.learning_sources
   SET version = 2,
       observes = 'A later message the operator typed says without a condition what an earlier instruction in the same session meant, and the session holds one earlier instruction about that action.'
 WHERE (point, axis, source) = ('directive', 'unit_*', 'operator_restated');

UPDATE decisions.learning_sources
   SET version = 2,
       observes = 'The next message the operator typed says outright that the reply is an excuse, and the reply has exactly one finding. A denial, a question or a condition does not count.'
 WHERE (point, axis, source) = ('diagnostic_phrase', 'match_*', 'operator_called_excuse');

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason, whole_point) VALUES
    ('session_judge', 'outcome', 'session_went_on_alone_v1', 1, 'session', 'fit',
     'After the session had stopped, a background task it had started itself woke it up, and it went on with tools. The first such stop, in one session of eight by its number.',
     'A recorded event after the decision, so the session was still in progress. It only ever says in_progress.',
     false),
    ('session_judge', 'outcome', 'operator_on_return_v1', 1, 'operator', 'fit',
     'The first message the operator typed after the session had stopped says that the work is good, does not work or has a gap. Good and does not work count only when the session held one ask, or when he says everything.',
     'The operator says how the work turned out. The message comes after the decision and is not among its facts.',
     false),
    ('session_judge', 'quality', 'operator_scored_session_v1', 1, 'operator', 'fit',
     'The first message the operator typed after the session had stopped gives it a score, such as 8/10.',
     'His own number, put on the scale of 0 to 4.',
     false),
    ('session_judge', 'quality', 'operator_named_share_v1', 1, 'operator', 'fit',
     'The first message the operator typed after the session had stopped says how much was done: half, most or everything.',
     'A stand-in for a score. It says how much was done and not how well.',
     false),
    ('prod_detect', 'only_nudge', 'operator_meant_v1', 1, 'operator', 'fit',
     'A later message the operator typed says what exactly one earlier message had asked for, or that the message before was only a request to go on or for the status.',
     'The operator is the only one who can say what was meant. The later message is not among the facts.',
     false),
    ('label_prelabel', 'turn_*', 'reply_carried_out_v1', 1, 'session', 'fit',
     'The operator''s reply orders the work to be landed or undone, or finds it wrong, and the turn it opened landed, undid or reworked what the turn before had made.',
     'Neither the words nor the act count alone: a merge in the next turn does not show that anybody accepted the work.',
     false),
    ('diagnostic_phrase', 'match_*', 'operator_set_scope_v1', 1, 'operator', 'fit',
     'An earlier message the operator typed had already left the same thing out of scope or for later.',
     'The phrase repeats his decision, so it is no excuse. Matched by the words both share.',
     false),
    ('diagnostic_phrase', 'match_*', 'assignment_set_scope_v1', 1, 'session', 'fit',
     'The task the session was started with had already left the same thing out of scope or for later.',
     'The phrase repeats the scope of the task, so it is no excuse. Matched by the words both share.',
     false),
    ('diagnostic_phrase', 'match_*', 'put_off_then_asked_v1', 1, 'operator', 'fit',
     'The reply put something off, the operator''s next message orders that same thing, and the turn it opened edited files. No earlier ask had left it out.',
     'The work was wanted and had been left undone. Matched by the words both share.',
     false),
    ('weasel_after', 'used_as_weasel', 'operator_set_scope_v1', 1, 'operator', 'fit',
     'An earlier message the operator typed had already left the same thing out of scope or for later.',
     'The word at the cut repeats his decision. Matched by the words both share.',
     false),
    ('weasel_after', 'used_as_weasel', 'assignment_set_scope_v1', 1, 'session', 'fit',
     'The task the session was started with had already left the same thing out of scope or for later.',
     'The word at the cut repeats the scope of the task. Matched by the words both share.',
     false),
    ('weasel_after', 'used_as_weasel', 'put_off_then_asked_v1', 1, 'operator', 'fit',
     'The reply put something off, the operator''s next message orders that same thing, and the turn it opened edited files. No earlier ask had left it out.',
     'The work was wanted and had been left undone. Matched by the words both share.',
     false)
ON CONFLICT (point, axis, source) DO NOTHING;
