-- #718: what a fleet did after a decision can teach mike only where the event proves the answer. These
-- are the sources that do, and what a wrong answer costs. Seven older label sources stop counting as an
-- answer to the whole decision: they rest on silence, on activity alone, or on the leaf judge's own verdicts.

SET LOCAL lock_timeout = '5s';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason)
VALUES
    ('fleet_triage', 'next_step', 'fleet_check_rerun_v1', 1, 'code', 'fit',
     'The next run of the same command, with every edit and every command that changed the machine in between. The exit code does not depend on the advice.',
     'A pass on untouched files shows a retry was enough. A pass after one kind of change shows what was at fault. Mixed changes are left out.'),
    ('fleet_stop_check', '*', 'fleet_stop_followed_v1', 1, 'session', 'review',
     'The question log and the mailbox: a linked answer or reply that the seat did nothing before, or a commit or report right after a push while nothing arrived.',
     'The cases are found by an open question or mail, which the facts of the decision also hold. A fit would learn how they were found.'),
    ('fleet_wake_check', 'wake', 'fleet_sender_released_v1', 1, 'session', 'review',
     'A sender with a blocking question to the seat that sat idle until the seat''s linked reply.',
     'It only ever shows that a message had to wake the seat, never that one could wait, and a rule already covers it.'),
    ('needs_operator', 'needs_operator', 'fleet_named_question_settled_v1', 1, 'session', 'fit',
     'A mail of the coordinator to the seat that names the routed question by its id, and a commit or report of the seat after it, before the operator wrote.',
     'The id ties the answer to the question, and the work after it shows that the answer was enough.'),
    ('needs_operator', 'needs_operator', 'fleet_coordinator_settled_v1', 1, 'session', 'review',
     'A mail of the coordinator that answers the question, and a commit or report of the seat after it, before the operator wrote.',
     'The mail is tied to the question by its words, not by a link.'),
    ('needs_operator', 'needs_operator', 'fleet_operator_spoke_v1', 1, 'operator', 'review',
     'The first message the operator typed to the seat or its coordinator while the question was open.',
     'Only the time ties it to the question.'),
    ('fleet_effort', 'step_*', 'fleet_step_landed_v1', 1, 'git', 'review',
     'A commit of the seat that holds a file the step edited.',
     'Only steps with an edit can be found this way, and the edit is among the facts. A fit would learn that an edit is work.'),
    ('fleet_effort', 'step_*', 'fleet_step_released_v1', 1, 'code', 'review',
     'The seat''s own check, which ran before the step began and ended while the step did nothing but sleep.',
     'Only steps that sleep can be found this way, and the sleep is among the facts.'),
    ('leaf_judge', 'criterion_*', 'leaf_named_check_after_v1', 1, 'code', 'fit',
     'The first run, after the verdict, of the command the criterion names, on the commit that was reported.',
     'The criterion itself says that this command decides it.'),
    ('gate_blame', 'whose', 'gate_first_bad_revision_v1', 1, 'code', 'fit',
     'Gate runs on two commits next to each other, the first green and the second red.',
     'It names the first bad commit without reading the failure.'),
    ('problem_solver', 'action', 'fleet_problem_came_back_v1', 1, 'session', 'review',
     'The same problem opened again after its remedy was carried out.',
     'It rules one remedy out and does not say which one was right.')
ON CONFLICT DO NOTHING;

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason)
SELECT asked.point, '*', 'blind_check', 1, 'operator', 'fit',
       'Words the operator typed after a decision was drawn and shown without mike''s answer.',
       'It covers both right and wrong answers of the whole point, with the chance of the draw recorded.'
  FROM unnest(ARRAY[
       'fleet_stop_check', 'fleet_wake_check', 'fleet_triage', 'fleet_commit_message', 'fleet_effort',
       'gate_blame', 'leaf_judge', 'problem_solver', 'needs_operator', 'code_finding_keep']) AS asked(point)
ON CONFLICT DO NOTHING;

-- Only a question that was routed can be answered by name, so this source shows part of the point.
UPDATE decisions.learning_sources
   SET whole_point = false
 WHERE source = 'fleet_named_question_settled_v1';

-- learning_policies.cutoffs keeps a fitted model to the chances its caller acts on. min_confidence asks for more
-- where a mistake costs more: cost / (cost + 1) is the point from which an answer is worth the risk that the
-- costlier one was true. It is never below the caller's cut-off. Below either the language model is asked.
INSERT INTO decisions.learning_policies (point, axis, min_confidence, error_costs, critical)
VALUES
    ('fleet_triage', 'next_step', 0.67, '{"fix_code": 2, "fix_env": 2}', '{}'),
    ('fleet_stop_check', 'waiting_on_something_running', 0.75, '{"false": 3}', '{}'),
    ('fleet_stop_check', 'question_to_coordinator_unanswered', 0.67, '{"false": 2}', '{}'),
    ('fleet_stop_check', 'final_message_claims_done', 0.75, '{"false": 3}', '{}'),
    ('fleet_wake_check', 'wake', 0.91, '{"wake": 10}', '{wake}'),
    ('fleet_commit_message', 'message_describes_diff', 0.6, '{}', '{}'),
    ('fleet_commit_message', 'diff_has_unmentioned_work', 0.6, '{}', '{}'),
    ('fleet_effort', 'step_*', 0.6, '{}', '{}'),
    ('gate_blame', 'whose', 0.5, '{}', '{}'),
    ('problem_solver', 'action', 0.5, '{}', '{}'),
    ('needs_operator', 'needs_operator', 0.91, '{"true": 10}', '{true}'),
    ('leaf_judge', 'criterion_*', 0.84, '{"false": 5}', '{false}'),
    ('leaf_judge', 'clause_*_*', 0.84, '{"false": 5}', '{false}'),
    ('leaf_judge', 'runs_check_*', 0.84, '{"false": 5}', '{false}'),
    ('leaf_judge', 'caveat_*', 0.84, '{"true": 5}', '{true}'),
    ('code_finding_keep', 'specific', 0.84, '{"false": 5}', '{false}'),
    ('code_finding_keep', 'defers', 0.84, '{"true": 5}', '{true}')
ON CONFLICT DO NOTHING;

UPDATE decisions.label_writers
   SET whole_point = false
 WHERE label_source = ANY (ARRAY[
       'acceptance_verdict', 'task_after_pass', 'next_task_state', 'next_stop_facts',
       'next_gate_pass', 'problem_after_24h', 'woken_seat_acted']);
