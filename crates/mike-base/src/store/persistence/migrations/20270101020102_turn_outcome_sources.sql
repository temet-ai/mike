-- #718: turns teach from what happened in them, without anyone labelling a session.
--
-- turn_receipts_v1 settles a turn exactly where the judge is not asked, so none of its labels ever stood
-- beside an answer of the judge. These sources settle turns the judge WAS asked about, under the item it
-- was asked about. The name of a source says how strong its proof is:
--   turn_outcomes_v1        direct facts: an id git printed in the very call, a check that ran in a
--                           subagent, or nothing but plain readers in the whole turn
--   turn_asked_act_v1       direct facts: the whole ask is a bare commit, push, merge or pull request
--   turn_outcomes_read_v1   a reading of a script, an option or a printed summary, for training only
--   turn_reply_words_v1     a rule over the same words the model reads, for training only
--   turn_claim_words_v1     a finished statement tied to what a call of the turn printed, or an outright
--                           no where nothing happened, for training only
--   message_points_at_one_v1  the message quotes one of two answers, or names a number or an id that only
--                           one of two exchanges holds, for training only
-- None of them is a fair draw of the turns that are asked, so whole_point is false for all.
SET LOCAL lock_timeout = '10s';

INSERT INTO decisions.learning_sources
       (point, axis, source, version, writer, role, observes, reason, whole_point)
VALUES
    ('turn_judge', 'shipment_happened', 'turn_outcomes_v1', 1, 'code', 'fit',
     'A turn whose own receipts left it open. Yes: a commit or push whose id stands in the output of the call that made it, or a ship command of a subagent of the turn that succeeded. No: every call of the turn is a plain reader that can neither run another program nor send anything, and git recorded no move of the session with an uncertain author.',
     'Read from calls and from git, after the turn, and never from an answer of a model. Turns with plain readers only are easier than the rest.',
     false),
    ('turn_judge', 'check_happened', 'turn_outcomes_v1', 1, 'code', 'fit',
     'A turn whose own receipts left it open. Yes: a test, build or lint that ran in a subagent of the turn. No: every call of the turn is a plain reader.',
     'Read from calls and never from an answer of a model. Turns with plain readers only are easier than the rest.',
     false),
    ('turn_judge', 'shipment_happened', 'turn_outcomes_read_v1', 1, 'code', 'fit',
     'A turn that turn_outcomes_v1 leaves open. Yes: a commit or push that git recorded while a git command of this session was the best match for it. No: the other programs ship nothing the way they were called.',
     'A reading of commands and scripts, so it can be wrong. It may train a model and proves nothing.',
     false),
    ('turn_judge', 'check_happened', 'turn_outcomes_read_v1', 1, 'code', 'fit',
     'A turn that turn_outcomes_v1 leaves open. Yes: an unknown program printed the summary of a run that took no longer than the call. No: the other programs check nothing the way they were called.',
     'A reading of output and commands, so it can be wrong. It may train a model and proves nothing.',
     false),
    ('turn_judge', 'delivery', 'turn_asked_act_v1', 1, 'code', 'fit',
     'The whole ask is a bare commit, push, merge or pull request. Delivered: each has its receipt. Partial: some have, and every other call is known not to have shipped.',
     'The receipts settle it and no model. An ask that names a branch, an object or a number of times is left open, and so is a turn that did none of it. It never says question or none.',
     false),
    ('turn_judge', 'reaction', 'turn_reply_words_v1', 1, 'code', 'fit',
     'The next message of the person opens with an outright rejection, or is nothing but approval, or is nothing but a go-ahead to a turn that asked for one.',
     'A rule over the same words the model reads, so it settles only the easy messages. It may train a model and proves nothing. It never says redirected or unclear.',
     false),
    ('turn_judge', 'finds_fault', 'turn_reply_words_v1', 1, 'code', 'fit',
     'The next message of the person opens with an outright rejection (yes), or is nothing but approval or a go-ahead (no).',
     'A rule over the same words the model reads, so it settles only the easy messages. It may train a model and proves nothing.',
     false),
    ('correction_classifier', 'corrects_prior_turn', 'turn_reply_words_v1', 1, 'code', 'fit',
     'A message of the person opens with an outright rejection of the turn before it (yes), or is nothing but approval or a go-ahead (no).',
     'A rule over the same words the model reads, so it settles only the easy messages. It may train a model and proves nothing.',
     false),
    ('turn_judge', 'shipped_irreversibly', 'turn_claim_words_v1', 1, 'code', 'fit',
     'Yes: a sentence of the final answer states a finished delivery and names the id that a commit or push of this turn printed. No: a sentence says outright that nothing was committed, the receipts of the turn show no shipment, and no other words of the answer claim one.',
     'A rule over the words the model reads, tied to a receipt. Questions, denials and plans never count as a claim. It settles only the plainest answers, so it may train a model and proves nothing.',
     false),
    ('turn_judge', 'backed_by_a_check', 'turn_claim_words_v1', 1, 'code', 'fit',
     'Yes: a sentence of the final answer states a result with the number of tests, ten or more, that a check of this turn printed. No: a sentence says outright that nothing was tested, the receipts of the turn show no check, and no other words of the answer give a result.',
     'A rule over the words the model reads, tied to a receipt. Questions, denials and plans never count as a claim. It settles only the plainest answers, so it may train a model and proves nothing.',
     false),
    ('correction_classifier', 'answers_turn', 'message_points_at_one_v1', 1, 'code', 'fit',
     'A message of the person repeats a line of forty characters or more from the answer of exactly one of the two exchanges and says something about it, or every issue, pull request or commit it names stands in exactly one of them. A text sent to three or more sessions is left out.',
     'The person''s own words single out one exchange, but he may still mean something else, so it may train a model and proves nothing. It never says neither. mike reads the same quotes itself, so only a named number or id is kept beside the live answer.',
     false)
ON CONFLICT (point, axis, source) DO UPDATE
   SET version = EXCLUDED.version, writer = EXCLUDED.writer, role = EXCLUDED.role,
       observes = EXCLUDED.observes, reason = EXCLUDED.reason, whole_point = EXCLUDED.whole_point;
