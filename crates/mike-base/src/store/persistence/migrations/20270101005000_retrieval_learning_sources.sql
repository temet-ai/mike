-- #718: which later events may teach mike how to pick a thread, a skill and a search
-- result, and how to tell one ask or one kind of mistake from another.
-- A search that nobody used a result of says nothing about the grades, but it was labelled right. The
-- old source is no longer read. Its rows stay as they are, and those with a used result are copied to
-- the source that replaces it.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.search_events ADD COLUMN IF NOT EXISTS decided_as uuid;

COMMENT ON COLUMN memory.search_events.decided_as IS
    'The search as the decision about its order names it: decisions.opportunities.subject_key is search:<decided_as>. NULL when no fitted model was in force for the order.';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason) VALUES
    ('thread_pick', '*', 'thread_named', 1, 'operator', 'fit',
     'The operator''s own message names one of the offered threads. The name is taken out of the message before the numbers are worked out.',
     'He said which thread he means. mike''s answer is not read.'),
    ('thread_pick', '*', 'thread_opened', 1, 'session', 'fit',
     'The first thread call of the turn reads an offered thread whose card mike had not sent to that session.',
     'The session chose it by itself. A thread whose card was sent first is left out, because the card may have led to it.'),
    ('thread_pick', '*', 'thread_opened_not_offered', 1, 'session', 'fit',
     'The first thread call of the turn reads a thread that was not among the options.',
     'None of the options was the right one. It has its own name so that a missing option can be told from work that has no thread.'),
    ('thread_pick', '*', 'thread_started', 1, 'session', 'fit',
     'The first thread call of the turn started a new thread.',
     'The work belonged to none of the threads that existed.'),
    ('skill_trigger', '*', 'skill_named', 1, 'operator', 'fit',
     'The operator''s own message names a skill that the session then loaded. The name is taken out of the message before the numbers are worked out.',
     'He said which skill he wants.'),
    ('skill_trigger', '*', 'skill_applied', 1, 'session', 'fit',
     'After loading a skill the session ran that skill''s program or script, or read its reference files, in the same turn.',
     'The skill was put to work on the task. The trigger question is only asked of draft skills, so mike''s answer had no part in it.'),
    ('skill_trigger', '*', 'skill_loaded', 1, 'session', 'review',
     'The session loaded a skill and nothing shows that it was used.',
     'A load shows what the session picked, not that the pick was right. It measures how often the right skill is offered.'),
    ('search_grade', '*', 'search_result_used', 1, 'session', 'fit',
     'After the search the session opened or cited one of the results it was shown.',
     'A use is read from the session''s calls and replies. Results that were not used give no row.'),
    ('repeats_group', '*', 'ask_sent_again', 1, 'operator', 'review',
     'In one session, within his next three messages, the operator sent nearly the same words again.',
     'It is found by how alike the words are, which is also what a fit reads. A fit on it learns only how it was found.'),
    ('repeats_group', '*', 'ask_added', 1, 'operator', 'fit',
     'The operator''s next message opens with also, one more thing or the like. Those words are taken out before the numbers are worked out.',
     'He says himself that it comes on top of what he asked before.'),
    ('repeats_group', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed, or a question he answered, after a decision was drawn and shown without mike''s answer.',
     'The turn or tool result that proves it is checked again every hour. A session that a program drives proves nothing, and the review on the decisions page, which shows mike''s answer, never counts here.'),
    ('semantic_tag', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed, or a question he answered, after a decision was drawn and shown without mike''s answer.',
     'The turn or tool result that proves it is checked again every hour. A session that a program drives proves nothing, and the review on the decisions page, which shows mike''s answer, never counts here.'),
    ('search_grade', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed, or a question he answered, after a decision was drawn and shown without mike''s answer.',
     'The turn or tool result that proves it is checked again every hour. A session that a program drives proves nothing, and the review on the decisions page, which shows mike''s answer, never counts here.'),
    ('thread_pick', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed, or a question he answered, after a decision was drawn and shown without mike''s answer.',
     'The turn or tool result that proves it is checked again every hour. A session that a program drives proves nothing, and the review on the decisions page, which shows mike''s answer, never counts here.'),
    ('skill_trigger', '*', 'blind_check', 1, 'operator', 'fit',
     'Words the operator typed, or a question he answered, after a decision was drawn and shown without mike''s answer.',
     'The turn or tool result that proves it is checked again every hour. A session that a program drives proves nothing, and the review on the decisions page, which shows mike''s answer, never counts here.')
ON CONFLICT (point, axis, source) DO NOTHING;

INSERT INTO decisions.learning_policies (point, axis, protected, error_costs) VALUES
    ('thread_pick', 'thread', ARRAY['none'], '{"none": 2}'),
    ('thread_pick', 'about_a_candidate_thread', ARRAY['false'], '{"false": 2}'),
    ('skill_trigger', '*', NULL, '{}'),
    ('search_grade', 'used_result', NULL, '{}'),
    ('repeats_group', '*', ARRAY['false'], '{"false": 2}')
ON CONFLICT (point, axis) DO NOTHING;

INSERT INTO decisions.label_writers (label_source, writer, whole_point)
VALUES ('search_result_opened', 'session', true)
ON CONFLICT (label_source) DO NOTHING;

INSERT INTO decisions.outcomes (record_id, label, label_source, evidence, labelled_at, writer)
SELECT o.record_id, o.label, 'search_result_opened', o.evidence, o.labelled_at, o.writer
  FROM decisions.outcomes o
  JOIN decisions.records r ON r.id = o.record_id AND r.point = 'search_grade'
 WHERE o.label_source = 'search_result_used'
   AND ((o.evidence ->> 'relevant_cited')::boolean OR (o.evidence ->> 'irrelevant_cited')::boolean)
ON CONFLICT (record_id, label_source, label) DO NOTHING;

INSERT INTO decisions.retired_labels (point, label_source, reason) VALUES
    ('search_grade', 'search_result_used',
     'a search whose results nobody used counted as right; search_result_opened replaces it')
ON CONFLICT (point, label_source) DO UPDATE SET reason = EXCLUDED.reason;
