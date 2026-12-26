-- #718: a stop that ended when an agent of the seat came back shows that the seat was waiting for it. The stop
-- check is not told which agents run, so this fact is no input of the decision. It is known only afterwards.
--
-- It settles waiting_on_something_running and no other question of the point:
--   question_to_coordinator_unanswered   an open question or mail is in the facts of the decision. Where none is
--                                        recorded, nothing later shows that one was open.
--   final_message_claims_done            it asks what a text says, and nothing that happens later answers that.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
VALUES ('fleet_stop_check', 'waiting_on_something_running', 'fleet_stop_own_work_v1', 1, 'code', 'fit',
        'The end of an agent the seat started before it stopped, when that end is what its next step came from and no mail came first. Or a commit or report after the seat was sent back, while nothing arrived and nothing of its own was running.',
        'The launch, the end and the step it started carry one id. Neither the facts nor the numbers of the decision hold it. It shows only seats that use agents, and those that were sent back.',
        false)
ON CONFLICT DO NOTHING;

UPDATE decisions.learning_sources
   SET observes = 'The question log, the mailbox and the background commands: a linked answer, reply or end of a command that the seat did nothing before.',
       reason = 'The cases are found by an open question, an open mail or a running command. The first two are in the facts of the decision, and a rule settles the third. A fit would learn how they were found.'
 WHERE point = 'fleet_stop_check'
   AND source = 'fleet_stop_followed_v1';
