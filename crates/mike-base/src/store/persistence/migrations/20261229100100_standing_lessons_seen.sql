-- #576: a standing supply row is recorded only for a lesson whose [lesson:N rev:M] line reached the
-- session in the mike-lessons.md block of its own requests. Capture reads the block's lesson ids
-- and keeps their union here, one row per session.

CREATE TABLE IF NOT EXISTS memory.standing_lessons_seen (
    session_id       bigint PRIMARY KEY REFERENCES sessions.sessions(id) ON DELETE CASCADE,
    first_request_id bigint NOT NULL,
    lesson_ids       bigint[] NOT NULL,
    seen_at          timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);

COMMENT ON TABLE memory.standing_lessons_seen IS
    'The lessons a session carried in the standing rules file block (".claude/rules/mike-lessons.md", '
    'heading "… — lessons mike learned for this project") of its own captured requests: the union '
    'of the [lesson:N rev:M] ids over every request that held the block. The supply-verdict pass '
    'records a standing supplied_items row only for a lesson in its session''s row here.';
COMMENT ON COLUMN memory.standing_lessons_seen.first_request_id IS
    'The first captured request that carried the block (requests.requests.id).';
COMMENT ON COLUMN memory.standing_lessons_seen.seen_at IS
    'When the first request carrying the block was captured.';
COMMENT ON COLUMN memory.standing_lessons_seen.updated_at IS
    'When a later request added lesson ids the row did not hold yet.';
