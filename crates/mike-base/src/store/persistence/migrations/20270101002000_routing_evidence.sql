-- #718: who named a mail's parent, what somebody decided about two projects, and which later events may
-- teach the points that route work: change authors, mail parents, thread status and projects.
SET LOCAL lock_timeout = '2s';

ALTER TABLE mailbox.messages ADD COLUMN IF NOT EXISTS reply_origin text;
ALTER TABLE mailbox.messages DROP CONSTRAINT IF EXISTS messages_reply_origin_check;
ALTER TABLE mailbox.messages ADD CONSTRAINT messages_reply_origin_check
    CHECK (reply_origin IN ('sender', 'reply_action', 'newest', 'inferred', 'none')) NOT VALID;

COMMENT ON COLUMN mailbox.messages.reply_origin IS
    'Who said which message this one answers. sender: the sending session named it. reply_action: it was picked with Reply in the conversation view; mike cannot tell who pressed it. inferred: mike worked it out. newest: the client took the newest message because mike did not decide. none: mike decided that it answers nothing. NULL: not said, which is every message before 27 December 2026.';

CREATE TABLE IF NOT EXISTS projects.pair_decisions (
    id                bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    source_project_id bigint      NOT NULL REFERENCES projects.projects (id) ON DELETE CASCADE,
    target_project_id bigint      NOT NULL REFERENCES projects.projects (id) ON DELETE CASCADE,
    decision          text        NOT NULL CHECK (decision IN ('same', 'different')),
    suggested         boolean     NOT NULL,
    facts             jsonb,
    decided_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT pair_decisions_two_projects CHECK (source_project_id <> target_project_id)
);

CREATE INDEX IF NOT EXISTS idx_pair_decisions_source ON projects.pair_decisions (source_project_id, id DESC);
CREATE INDEX IF NOT EXISTS idx_pair_decisions_target ON projects.pair_decisions (target_project_id, id DESC);

COMMENT ON TABLE projects.pair_decisions IS
    'What a person decided about two projects: the same repository (they were made one) or different ones. Rows are added, and the newest one of a pair counts. A pair without a row was not decided, which says nothing.';
COMMENT ON COLUMN projects.pair_decisions.suggested IS
    'Whether mike had suggested the pair when the person decided.';
COMMENT ON COLUMN projects.pair_decisions.facts IS
    'What mike knew about both projects at that moment, as its question shows it. NULL: it could not be read.';

CREATE TABLE IF NOT EXISTS workspace.change_author_history (
    machine_uuid uuid        PRIMARY KEY REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    before_id    bigint      NOT NULL,
    done_at      timestamptz
);

COMMENT ON TABLE workspace.change_author_history IS
    'How far a machine has read back through its own hard file changes for ones whose author is proven. It reads from the newest to the oldest, once.';

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, observes, reason) VALUES
    ('change_author', 'who', 'shell_text', 1, 'session', 'fit',
     'The lines a change added, found in the shell command of one of the sessions at work. The file and the command exist before any question is asked.',
     'Exact text in one command, and in no other, is who wrote it. The text itself is not among the numbers a fit reads. It covers only files whose content stood in a command.'),
    ('mail_reply_link', 'which', 'explicit_parent', 1, 'session', 'fit',
     'The message id in the sender''s own send call. Links that mike or a client worked out are left out.',
     'The sender says which message it answers. Only cases with two or more messages to choose from.'),
    ('mail_reply_link', 'which', 'reply_action', 1, 'session', 'fit',
     'The message on which Reply was pressed in mike''s conversation view, which suggests none.',
     'The page keeps the message''s id with the draft, so the reply answers exactly that one. Nothing proves who pressed it, so it is not counted as the operator''s word.'),
    ('mail_reply_link', 'which', 'new_subject', 1, 'session', 'review',
     'A send that opens a subject and names no message, by a session that names one in other sends.',
     'It is the sender''s choice of thread and does not prove that no earlier message is answered.'),
    ('thread_status', '*', 'status_with_state', 1, 'session', 'fit',
     'The status a session wrote together with the last state of a thread, where mike had suggested none.',
     'The writer of the state says what it amounts to.'),
    ('thread_status', '*', 'work_continued', 1, 'session', 'fit',
     'A later checkpoint that replaced the state while the thread stayed open.',
     'Work that went on was not finished. After more than a day it leaves open whether the thread was parked.'),
    ('project_merge', 'same', 'project_decision', 1, 'operator', 'fit',
     'A person made two projects one, or said that they are different, where mike had not suggested the pair.',
     'Nobody deciding is not a no: a pair without a decision gives no row.'),
    ('project_merge', 'same', 'decision_on_suggestion', 1, 'operator', 'review',
     'The same decision about a pair that mike had suggested.',
     'The person saw the suggestion first, so it shows whether suggestions are accepted and cannot teach a fit.')
ON CONFLICT (point, axis, source) DO UPDATE
   SET version = excluded.version, writer = excluded.writer, role = excluded.role,
       observes = excluded.observes, reason = excluded.reason;

INSERT INTO decisions.learning_policies (point, axis, min_gain, protected, error_costs) VALUES
    ('change_author', 'who', 0.02, NULL, '{"unknown": 3}'),
    ('thread_status', 'finished', 0.02, '{false}', '{"false": 3}'),
    ('thread_status', 'parked', 0.02, '{false}', '{"false": 3}'),
    ('project_merge', 'same', 0.02, '{false}', '{"false": 5}')
ON CONFLICT (point, axis) DO NOTHING;

INSERT INTO decisions.learning_sources (point, axis, source, version, writer, role, whole_point, observes, reason) VALUES
    ('change_author', 'who', 'blind_check', 1, 'operator', 'fit', true,
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'It covers files whose text stood in no command, and changes that none of the sessions made.'),
    ('mail_reply_link', 'which', 'blind_check', 1, 'operator', 'fit', true,
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'The only proof that a mail answers none of the earlier ones. Senders say only which one they answer.'),
    ('docs_agent', '*', 'blind_check', 1, 'operator', 'fit', true,
     'Words the operator typed after a decision was drawn and shown without mike''s answer.',
     'The only proof that a document did not need a change. That nobody edited it proves nothing.'),
    ('blocked_dialog', 'which', 'later_signature', 1, 'code', 'fit', false,
     'A screen that mike once had to ask about and that a sentence of Claude Code''s own, added since, names.',
     'The sentence stands in the program itself. It covers only dialogs whose sentence is known by now.'),
    ('log_group', 'same', 'call_site', 1, 'code', 'fit', false,
     'The file and line that wrote each of two log lines. One place with the same failure is one event. Two places are two, when lines of both were written side by side by one build.',
     'The place is not among the numbers a fit reads. It covers mike''s own log, and the fit answers for lines of other logs, which do not name it.')
ON CONFLICT (point, axis, source) DO UPDATE
   SET version = excluded.version, writer = excluded.writer, role = excluded.role,
       whole_point = excluded.whole_point, observes = excluded.observes, reason = excluded.reason;

INSERT INTO decisions.learning_policies (point, axis, min_gain, protected, error_costs) VALUES
    ('blocked_dialog', 'which', 0.02, NULL, '{"unknown": 3}'),
    ('log_group', 'same', 0.02, '{false}', '{"false": 5}')
ON CONFLICT (point, axis) DO NOTHING;

UPDATE decisions.label_writers SET whole_point = false WHERE label_source = 'asker_followed_up';
