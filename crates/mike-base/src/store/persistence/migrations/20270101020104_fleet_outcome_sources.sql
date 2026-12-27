-- #718: what a fleet, a commit or a document came to later teaches each of these points, with nobody labelling.
-- Every source here names a later event and none reads mike's own answer. Each proves only the cases its event
-- reaches, so whole_point stays false: these examples train and are scored apart, and a win on them alone puts no
-- model in force.
--
-- Four questions get no source. The figures are from the live data of 120 days until 27 Dec 2026:
--   fleet_stop_check / final_message_claims_done     It asks what the words of a message say. Of 41 stops with a report
--                                                    as the next act and nothing new, 20 messages used any word for done,
--                                                    so the later act does not show what the message claimed.
--   code_finding_keep / defers                       It asks what a reason mainly argues. One reason to keep in 48 names an
--                                                    issue, and one excused finding was fixed later.
--   leaf_judge / runs_check_*                        Only the tests that both commands ran could prove it. Of 32 named
--                                                    commands beside another exercised one, none had both receipts,
--                                                    and no seat ran the named one in its shell either.
--   leaf_judge / clause_*_*                          17 clauses have an item of the worker or a passing test in their
--                                                    own words. The numbers of the question already hold that overlap,
--                                                    so a fit would learn how the cases were found.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
VALUES
    ('fleet_triage', 'next_step', 'fleet_retry_verified_v1', 1, 'code', 'fit',
     'The next run of exactly the same command, which passed whole on the same unmoved tree. No file changed in between, and the seats ran nothing but commands that read.',
     'The retry alone was enough: it passed with nothing changed. It only ever says retry.', false),
    ('fleet_triage', 'next_step', 'fleet_failure_persisted_v1', 1, 'code', 'fit',
     'The same failure in runs before this one, then a pass after only edits of code or only a change of the machine.',
     'A rerun had already failed the same way, so chance is an unlikely cure. Only one kind of change stood before the pass.', false),
    ('fleet_stop_check', '*', 'fleet_stop_reported_v1', 1, 'session', 'fit',
     'A report as the next act after a stop, while no file changed, no check ran, no answer or reply came and nothing of the seat was running.',
     'All the report needed was there at the stop, so the seat waited for nothing. A question still open at the report held nothing up.', false),
    ('fleet_wake_check', 'wake', 'fleet_woken_turn_v1', 1, 'git', 'fit',
     'A commit with a file the message names: in the turn the message started, or only in a later turn while the first did nothing and the sender was not blocked.',
     'It shows when the seat used the message. A turn without work alone settles nothing. Messages that a rule wakes the seat for are left out, because the model is never asked about them.', false),
    ('fleet_effort', 'step_*', 'fleet_step_outcome_v1', 1, 'code', 'fit',
     'What came of a step: a file it names landed in a commit of the seat, its only calls sent a mail that arrived, or the check it slept on ended.',
     'Each label has an event of its own, and a step with two of them is left out. It replaces two sources that each saw one label.', false),
    ('fleet_commit_message', 'message_describes_diff', 'commit_reworded_v1', 1, 'git', 'fit',
     'Two commits of one session with the same parent and the same files, and another message.',
     'The author replaced the message for an unchanged change. Only authors who looked again are seen, so it never proves a model.', false),
    ('fleet_commit_message', 'diff_has_unmentioned_work', 'commit_split_v1', 1, 'git', 'fit',
     'A commit that its author also made as several commits, with the same parent and the same files at the end.',
     'The parts say what the change held. A split can also follow a commit policy, so it never proves a model.', false),
    ('needs_operator', 'needs_operator', 'fleet_operator_answered_v1', 1, 'operator', 'fit',
     'The first message the operator typed to the seat or its coordinator while the question was open, where its words are those of the question.',
     'Time and words both tie the answer to the question, and he answered before the coordinator did. Questions that a rule gives to him are left out.', false),
    ('leaf_judge', 'criterion_*', 'leaf_named_check_before_v1', 1, 'code', 'fit',
     'The newest run, before the verdict, of exactly the command the criterion names, on the commit that was reported, where the judge was not told of it.',
     'The criterion asks for nothing but that command. mike ran it and kept the exit code.', false),
    ('leaf_judge', 'caveat_*', 'leaf_caveat_named_v1', 1, 'session', 'fit',
     'The criterion ids the worker put first in each item it reported as unproven. No newer report on that commit says otherwise and no green run of the named check stands against it.',
     'The worker says which criterion an item is about, before any verdict. It can still name a criterion that does not ask for the item, so this is weak and never proves a model. The numbers of the question leave ids out.', false),
    ('problem_solver', 'action', 'fleet_remedy_verified_v1', 1, 'code', 'fit',
     'A named check that was red before the decision and green after its only remedy was carried out, with nothing else changed in between and the problem not back.',
     'The check does not depend on the advice. A recommendation nobody carried out, or two remedies at once, teach nothing.', false),
    ('code_finding_keep', 'specific', 'code_exception_accepted_v1', 1, 'operator', 'fit',
     'The operator accepted a reason that a rule had sent to him.',
     'He ruled on the reason itself. The rule goes by the severity and the number of exceptions, which says nothing about the reason.', false),
    ('code_finding_keep', 'specific', 'code_exception_reversed_v1', 1, 'code', 'fit',
     'The same finding on the same line of a file of the same size in the same checkout, raised again after the exception and then fixed.',
     'The code was unchanged and somebody fixed it after all, so the reason did not hold.', false),
    ('docs_agent', '*', 'docs_pass_followed_v1', 1, 'git', 'fit',
     'A later commit for the same issue, within a week and not by the docs agent, that edited a document of the category.',
     'Somebody edited it after the change. The edit may have another cause, so this is weak and never proves a model. It only says yes: a document nobody edited proves nothing.', false),
    ('docs_agent', '*', 'docs_contract_unchanged_v1', 1, 'git', 'fit',
     'What the documents of the category describe is the same before and after: only test files changed under crates or scripts, or no route or page file was added or removed.',
     'The files prove it, without anybody having looked at the documents. Where a document was edited later all the same, the case is left out. Schema has no such proof.', false)
ON CONFLICT (point, axis, source) DO NOTHING;

-- With a report as the other outcome, an answer that ended a stop is no longer the only thing a fit can learn.
UPDATE decisions.learning_sources
   SET role = 'fit',
       whole_point = false,
       reason = 'The seat did nothing until the linked answer, reply or end of a command came. Reports made without one give the other side, some of them with a question still open.'
 WHERE point = 'fleet_stop_check'
   AND source = 'fleet_stop_followed_v1';

-- Version 2 counts a run of exactly the named command and nothing around it. Rows of version 1 stop counting.
UPDATE decisions.learning_sources
   SET version = 2,
       observes = 'The first run, after the verdict, of exactly the command the criterion names, on the commit that was reported.',
       reason = 'The criterion asks for nothing but this command.'
 WHERE point = 'leaf_judge'
   AND source = 'leaf_named_check_after_v1';

-- Version 2 never takes a rerun that failed on something else for a retry that helped, and leaves the verified
-- retries to their own source.
UPDATE decisions.learning_sources
   SET version = 2,
       reason = 'A pass after one kind of change shows what was at fault. Mixed changes, and a rerun of unchanged files that failed on something else, are left out.'
 WHERE point = 'fleet_triage'
   AND source = 'fleet_check_rerun_v1';

-- Version 2 needs every commit of the range on the list, no green gate after the one it names, and the same failure
-- in the gate receipts of that commit and of the one asked about. It stays apart from proof: 586 of 590 gates ran
-- once on a commit until 27 Dec 2026, so nothing shows that the result would repeat.
UPDATE decisions.learning_sources
   SET version = 2,
       observes = 'Gate runs on two commits next to each other, the first green and the second red, in a range that leaves out no commit of this run or of others, with the same failure as the one asked about.',
       reason = 'It names the first commit the gate broke on in the same way. The run was not repeated, so this never proves a model.'
 WHERE point = 'gate_blame'
   AND source = 'gate_first_bad_revision_v1';

-- fleet_step_outcome_v1 reads what these two read. Their rows stay as the record of older examples, and nothing writes
-- or uses them any more.
UPDATE decisions.learning_sources
   SET role = 'review',
       whole_point = false,
       reason = 'Retired: fleet_step_outcome_v1 replaces it with one label for each event. ' || reason
 WHERE point = 'fleet_effort'
   AND source IN ('fleet_step_landed_v1', 'fleet_step_released_v1')
   AND reason NOT LIKE 'Retired: %';
