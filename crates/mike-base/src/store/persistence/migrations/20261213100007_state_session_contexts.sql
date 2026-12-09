-- #626 change A: one row per context of a session. A context starts at first sight, at a
-- compaction the proxy sees (summary_sha256, root_request_id, proxy_began_at, sighted_at), or at a
-- compaction or clear a client reports (report_id, client_reported_at). reported_by is who wrote
-- the row first. summary_sha256 is a fingerprint compared within one session's few rows under the
-- writer's advisory lock; it is not indexed.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS state.session_contexts (
    id                 bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    session_id         bigint      NOT NULL REFERENCES sessions.sessions (id) ON DELETE CASCADE,
    began_at           timestamptz NOT NULL,
    cause              text        NOT NULL CHECK (cause IN ('first', 'compacted', 'cleared')),
    summary_sha256     bytea,
    root_request_id    bigint      REFERENCES requests.requests (id) ON DELETE SET NULL,
    proxy_began_at     timestamptz,
    sighted_at         timestamptz,
    report_id          bigint      REFERENCES state.session_context_reports (id) ON DELETE SET NULL,
    client_reported_at timestamptz,
    reported_by        text        NOT NULL CHECK (reported_by IN ('proxy', 'tether', 'first_sight'))
);

CREATE UNIQUE INDEX IF NOT EXISTS session_contexts_report_key
    ON state.session_contexts (report_id) WHERE report_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS session_contexts_session_began_idx
    ON state.session_contexts (session_id, began_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS session_contexts_root_request_idx
    ON state.session_contexts (root_request_id) WHERE root_request_id IS NOT NULL;

-- The session's current context: the row that began last, the higher id on a tie.
CREATE OR REPLACE FUNCTION state.current_context(p_session_id bigint)
RETURNS SETOF state.session_contexts
LANGUAGE sql STABLE PARALLEL SAFE ROWS 1 AS $$
SELECT c.id, c.session_id, c.began_at, c.cause, c.summary_sha256, c.root_request_id,
       c.proxy_began_at, c.sighted_at, c.report_id, c.client_reported_at, c.reported_by
  FROM state.session_contexts c
 WHERE c.session_id = p_session_id
 ORDER BY c.began_at DESC, c.id DESC
 LIMIT 1
$$;
