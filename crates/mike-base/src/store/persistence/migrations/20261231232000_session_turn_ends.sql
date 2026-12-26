-- #1082: when a session's last turn ended, as its client reports it (tether, `turn_ended` in
-- POST /api/sessions/{id}/client-report). memory.operator_turns.closed_at is set only by the
-- session's next prompt or after 30 idle minutes, and it has to stay open until then, because a
-- later request can still join the turn. So the end is a fact of its own: one row a session, the
-- newest end.
--
-- ended_at is the client's clock, the clock its requests are stamped with, and is compared with
-- those only. reported_at is this database's clock, and is what a waiting condition is compared
-- with, as closed_at is. outcome is how the turn ended: answer, aborted, refusal or error.
-- duration_ms is how long it ran, and tells its answer from the one before it.
SET LOCAL lock_timeout = '2s';

CREATE TABLE IF NOT EXISTS state.session_turn_ends (
    session_id  bigint      PRIMARY KEY REFERENCES sessions.sessions (id) ON DELETE CASCADE,
    ended_at    timestamptz NOT NULL,
    outcome     text,
    duration_ms bigint      CHECK (duration_ms >= 0),
    reported_at timestamptz NOT NULL DEFAULT now()
);

CREATE OR REPLACE FUNCTION mike.notify_row_changed_session_turn_ends()
RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    session uuid;
BEGIN
    SELECT s.session_uuid INTO session
      FROM sessions.sessions s
     WHERE s.id = NEW.session_id;
    PERFORM pg_notify('proxy.row_changed', json_build_object(
        'table',      'session_turn_ends',
        'id',         NEW.session_id::text,
        'session_id', session::text,
        'op',         TG_OP
    )::text);
    RETURN NULL;
END; $$;

DROP TRIGGER IF EXISTS trg_session_turn_ends_row_changed ON state.session_turn_ends;
CREATE TRIGGER trg_session_turn_ends_row_changed
AFTER INSERT OR UPDATE OF ended_at ON state.session_turn_ends
FOR EACH ROW EXECUTE FUNCTION mike.notify_row_changed_session_turn_ends();

-- Every turn end mike knows, once each, at the time mike learned of it. A reported turn counts from
-- its report, and its later closed_at says nothing new. A turn that was not reported, or whose main
-- thread went on for more than 2 seconds after the last reported end, counts from closed_at as
-- before; a side request after the last answer (Claude Code's monitor) is not going on.
--
-- answered says whether the turn's last answer can be read yet: the newest main request belongs to
-- this turn and did not stop for a tool. The report can come before mike has stored that answer.
-- A turn that was aborted or failed has none to wait for, and after 10 seconds nothing is waited
-- for.
--
-- Read it for one session, given as a value or through a lateral join: a plain join reads every
-- turn there is.
CREATE OR REPLACE VIEW state.turn_ends AS
SELECT e.session_id,
       e.reported_at AS known_at,
       (e.outcome IN ('aborted', 'error')
        OR e.reported_at < now() - interval '10 seconds'
        OR COALESCE(last.is_answer, false)) IS TRUE AS answered
  FROM state.session_turn_ends e
  LEFT JOIN LATERAL (
      SELECT sr.code IS DISTINCT FROM 'tool_use'
             AND (e.duration_ms IS NULL
                  OR r.completed_at >= e.ended_at - e.duration_ms * interval '1 millisecond')
             AS is_answer
        FROM requests.requests r
        JOIN requests.turn_origins o ON o.id = r.turn_origin_id
        LEFT JOIN responses.responses a ON a.request_id = r.id
        LEFT JOIN responses.stop_reasons sr ON sr.id = a.stop_reason_id
       WHERE r.session_id = e.session_id
         AND r.completed_at IS NOT NULL
         AND r.completed_at <= e.ended_at + interval '2 seconds'
         AND r.claude_code_agent_id IS NULL
         AND o.code IN ('primary', 'primary_first')
       ORDER BY r.completed_at DESC
       LIMIT 1
  ) last ON true
UNION ALL
SELECT t.session_id, t.closed_at, true
  FROM memory.operator_turns t
  LEFT JOIN state.session_turn_ends e ON e.session_id = t.session_id
 WHERE t.closed_at IS NOT NULL
   AND (e.session_id IS NULL
        OR EXISTS (
            SELECT 1
              FROM requests.requests r
              JOIN requests.turn_origins o ON o.id = r.turn_origin_id
             WHERE r.operator_turn_id = t.id
               AND r.completed_at > e.ended_at + interval '2 seconds'
               AND r.claude_code_agent_id IS NULL
               AND o.code IN ('primary', 'primary_first')));
