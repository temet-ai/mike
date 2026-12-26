-- #718: the captured request a decision was made for. A request is shaped under a number of the process and
-- gets its id only when it is captured, and a client asks before it sends anything, so the decision itself
-- cannot know the id.
SET LOCAL lock_timeout = '2s';

CREATE TABLE decisions.attempt_requests (
    attempt_id uuid PRIMARY KEY,
    request_id bigint NOT NULL REFERENCES requests.requests (id) ON DELETE CASCADE,
    how text NOT NULL CHECK (how IN ('request', 'prompt', 'tool_result')),
    linked_at timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX idx_attempt_requests_request ON decisions.attempt_requests (request_id);

COMMENT ON TABLE decisions.attempt_requests IS
    'The request that a decision attempt was made for, written when that request was captured. An attempt without a row belongs to no request that is known: it is never matched by time.';
COMMENT ON COLUMN decisions.attempt_requests.how IS
    'request: mike decided while it shaped this very request. prompt: a client asked before it sent the prompt, and this is the first request of the same session that carried the whole prompt. If the session had asked twice about the same text and nobody can say which, there is no row. tool_result: a client asked after a tool step and named the tool call that the step ended with, and this is the first request of the same session with the result of that call.';
COMMENT ON COLUMN decisions.opportunities.request_id IS
    'The stored request the decision was about, where the caller knows it. lesson_supply and recall_topic do not: see decisions.attempt_requests.';
