-- #342: one row per lesson selection, on the client route (mod, POST /api/lessons/for-prompt) and the
-- proxy's session_lessons stage, with what each filter dropped and why the selection supplied nothing.
CREATE TABLE IF NOT EXISTS memory.lesson_supply_calls (
    id               bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id       bigint      NOT NULL REFERENCES sessions.sessions(id) ON DELETE CASCADE,
    route            text        NOT NULL CHECK (route IN ('mod', 'proxy')),
    called_at        timestamptz NOT NULL DEFAULT now(),
    pool             integer     NOT NULL DEFAULT 0,
    not_injection    integer     NOT NULL DEFAULT 0,
    agent            integer     NOT NULL DEFAULT 0,
    own              integer     NOT NULL DEFAULT 0,
    held             integer     NOT NULL DEFAULT 0,
    topic_withheld   integer     NOT NULL DEFAULT 0,
    jev_held_earlier integer     NOT NULL DEFAULT 0,
    below_floor      integer     NOT NULL DEFAULT 0,
    over_budget      integer     NOT NULL DEFAULT 0,
    jev_held         integer     NOT NULL DEFAULT 0,
    best_score       real,
    floor            real,
    semantic_ready   boolean,
    supplied         integer     NOT NULL,
    reason           text        NOT NULL CHECK (reason IN (
                         'supplied', 'off', 'state_unknown', 'no_candidates', 'own', 'held',
                         'topic_withheld', 'jev_held_earlier', 'below_floor', 'over_budget',
                         'jev_held'))
);

COMMENT ON TABLE memory.lesson_supply_calls IS 'One row per lesson selection (route mod: POST /api/lessons/for-prompt; route proxy: the session_lessons stage): how many candidates each filter dropped, the best relevance score and the floor, how many lessons were supplied, and the first filter that left no candidates (reason). Written in the background after the answer.';

CREATE INDEX IF NOT EXISTS idx_lesson_supply_calls_called_at ON memory.lesson_supply_calls (called_at);
CREATE INDEX IF NOT EXISTS idx_lesson_supply_calls_session ON memory.lesson_supply_calls (session_id, called_at);
