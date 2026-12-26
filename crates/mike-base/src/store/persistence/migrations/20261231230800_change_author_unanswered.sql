-- #1050: a file change or ref move whose author the code could not prove waits here until the model
-- has answered, so an outage of the model or a restart of mike loses no question.
SET LOCAL lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS workspace.change_author_questions (
    change_event_id bigint      PRIMARY KEY REFERENCES workspace.change_events (id) ON DELETE CASCADE,
    machine_uuid    uuid        NOT NULL REFERENCES projects.machines (machine_uuid) ON DELETE CASCADE,
    edits_from      timestamptz NOT NULL,
    shells_from     timestamptz NOT NULL,
    changed_at      timestamptz NOT NULL,
    ref_home        text,
    tries           integer     NOT NULL DEFAULT 0 CHECK (tries >= 0),
    ask_after       timestamptz NOT NULL,
    settled_at      timestamptz,
    CONSTRAINT change_author_questions_window CHECK (edits_from <= changed_at AND shells_from <= changed_at)
);

CREATE INDEX IF NOT EXISTS idx_change_author_questions_machine_ask_after
    ON workspace.change_author_questions (machine_uuid, ask_after);

COMMENT ON TABLE workspace.change_author_questions IS
    'One row per change event whose author code could not prove and the model is asked about. The row is written with the event''s author set to unanswered, and stays open until the model answers or code names the author after all. Rows go three days after the change.';
COMMENT ON COLUMN workspace.change_author_questions.machine_uuid IS
    'The machine that recorded the change: it has the checkout, so it asks.';
COMMENT ON COLUMN workspace.change_author_questions.edits_from IS
    'Start of the window in which edit tool calls count for this change. It ends at changed_at.';
COMMENT ON COLUMN workspace.change_author_questions.shells_from IS
    'Start of the window in which running shell commands count for this change. It ends at changed_at.';
COMMENT ON COLUMN workspace.change_author_questions.ref_home IS
    'For a commit or push: the worktree that held the moved ref when the change was marked, whose shell commands count too. NULL for a file and when no single worktree held the ref.';
COMMENT ON COLUMN workspace.change_author_questions.tries IS
    'How often the model gave this one change no usable answer or ran out of time. A model that cannot be reached does not count.';
COMMENT ON COLUMN workspace.change_author_questions.settled_at IS
    'When the author was stored, a session or nobody. NULL while the question is open. Findings on the change are told to the session for a day from here.';
