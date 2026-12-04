-- Every source-tagged block (<system-reminder source="...">) that reached a session's context,
-- read from the request mike forwarded, whichever sender placed it: the proxy's stages, or the
-- client (tether's hook context, which Claude Code escapes as &lt;system-reminder ...>).
--
-- root_request_id is the request that started the context the block is in: the session's first
-- request, or the first request after a compaction (thread.type "create"). A block counts as held
-- only under its root, so a compaction starts an empty set and a block it cut off may go again.
-- carrier 'context' rows are blocks a create request's earlier messages still carry (the history a
-- compaction kept), recorded so a restart can rebuild what the session holds.
--
-- repeat_of_request_id is set when the block arrived while the session already held the same
-- source and content under the same root: a repeat. carrier 'missed' rows are blocks the previous
-- root held that a re-create (thread.type create after the server thread expired, no compaction
-- summary) did not carry again: the API then drops the thinking after them. For those,
-- repeat_of_request_id is the request that first carried the block. The injection_repeats Wright
-- check reads both.

CREATE TABLE IF NOT EXISTS requests.injected_blocks (
    id                   bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_uuid         uuid        NOT NULL,
    request_id           bigint      NOT NULL,
    root_request_id      bigint      NOT NULL,
    source               text        NOT NULL,
    content_sha256       text        NOT NULL,
    carrier              text        NOT NULL CHECK (carrier IN ('proxy', 'client', 'context', 'missed')),
    repeat_of_request_id bigint      NULL,
    seen_at              timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_injected_blocks_session_root
    ON requests.injected_blocks (session_uuid, root_request_id);

CREATE INDEX IF NOT EXISTS idx_injected_blocks_repeats
    ON requests.injected_blocks (seen_at DESC)
    WHERE repeat_of_request_id IS NOT NULL;

COMMENT ON TABLE requests.injected_blocks IS 'Source-tagged blocks that reached a session, read from each forwarded main-lane request, with the sender (proxy, client, or context kept from earlier messages) and the request that first carried the same block under the same thread root when this one is a repeat; carrier missed marks a held block a re-create did not replay.';
