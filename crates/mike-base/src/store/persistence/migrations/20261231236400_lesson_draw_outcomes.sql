-- #714: what a session did after a held lesson was drawn to go out, or was drawn to stay back. Both are
-- read the same way, so the two groups can be compared.
SET LOCAL lock_timeout = '5s';

CREATE TABLE decisions.lesson_draw_outcomes (
    draw_id bigint PRIMARY KEY REFERENCES decisions.lesson_draws (id) ON DELETE CASCADE,
    revision integer NOT NULL CHECK (revision > 0),
    censored text CHECK (censored IN ('no_request', 'no_capture', 'text_changed', 'nothing_to_check')),
    orders boolean,
    bans boolean,
    names_moment boolean,
    request_id bigint,
    began_at timestamptz,
    closed_at timestamptz,
    did boolean,
    broke boolean,
    came_up boolean,
    did_before boolean,
    told boolean,
    delivered boolean,
    reached_otherwise boolean,
    reached_later boolean,
    later_requests integer CHECK (later_requests >= 0),
    did_later boolean,
    broke_later boolean,
    available_at timestamptz NOT NULL,
    recorded_at timestamptz NOT NULL,
    checked_at timestamptz NOT NULL,
    CONSTRAINT lesson_draw_outcomes_censored_or_seen
        CHECK ((censored IS NULL) = (did IS NOT NULL OR broke IS NOT NULL)),
    CONSTRAINT lesson_draw_outcomes_later_needs_requests
        CHECK (coalesce(later_requests, 0) > 0 OR (did_later IS NULL AND broke_later IS NULL))
);

CREATE INDEX idx_lesson_draw_outcomes_checked ON decisions.lesson_draw_outcomes (checked_at);

COMMENT ON TABLE decisions.lesson_draw_outcomes IS
    'What the session did in the window that a draw opened, one row per draw of decisions.lesson_draws, drawn or not. The window is the turn of the request the decision was for and the machine turns up to the next message. It never depends on whether the lesson arrived: a delivery that failed stays in its group. A draw without a row is not looked at yet.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.censored IS
    'Why nothing is known: the lesson''s text was changed since the draw, the text names no command or tool to look for, no request of the session belongs to the decision, or the capture has gaps. Never a no.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.orders IS
    'The lesson''s text orders a command or tool that can be looked for. Known before the draw, like bans (it bans one outright) and names_moment (it names the moment it is for). NULL when the text was changed since. A null did where orders is true is an outcome that was lost.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.did IS
    'The session ran a command or tool that the lesson orders. false: the window is whole and it did not. That is a fact about the session, not that it ignored the lesson, which it may never have seen.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.broke IS
    'The session ran a command or tool that the lesson bans outright.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.did_before IS
    'It had done so earlier in the session, before the draw.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.told IS
    'The prompt that opened the window names the command or tool.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.delivered IS
    'This very draw put these words into a request of the window that completed. Always false for a lesson that was kept back. A supply of another decision does not count here.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.reached_otherwise IS
    'The same words reached the same agent in the window through another decision. NULL when a supply of the lesson does not say which words or whose decision it was, or the capture has gaps.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.reached_later IS
    'The same words reached the same agent after the window, up to the end of the context. The outcome is read on in both groups all the same: ending only one of them there would make them differ by more than the draw.';
COMMENT ON COLUMN decisions.lesson_draw_outcomes.did_later IS
    'The same after the window, up to the end of the session''s context. Known once that context has ended or the session was quiet for a day, and only if requests followed.';
