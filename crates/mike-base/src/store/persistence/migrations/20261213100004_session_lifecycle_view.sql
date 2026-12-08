-- #626 change A: every reader of a session's liveness and end reads this view. It joins the
-- registration row because binaries older than change A write only the registration: a release
-- there ends the session, and a re-registration or lease renewal there reopens it.
-- lease_renewed_at is the later of the registration time and the last renewal (the lease runs
-- 15 minutes past it). ended_reason is the session's own reason when its ended_at is the end that
-- holds, and 'released' only when the release is strictly later.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE VIEW sessions.session_lifecycle AS
SELECT x.session_id,
       sessions.lifecycle(x.last_seen, x.last_heartbeat_at, x.ended_at,
                          x.lease_renewed_at, x.released_at) AS lifecycle,
       sessions.effective_end(x.last_seen, x.last_heartbeat_at, x.ended_at,
                              x.lease_renewed_at, x.released_at) AS ended_at,
       CASE
           WHEN sessions.effective_end(x.last_seen, x.last_heartbeat_at, x.ended_at,
                                       x.lease_renewed_at, x.released_at) IS NULL THEN NULL
           WHEN x.ended_at IS NOT NULL
                AND (x.released_at IS NULL OR x.released_at <= x.ended_at) THEN x.ended_reason
           ELSE 'released'
       END AS ended_reason,
       greatest(x.last_seen, x.last_heartbeat_at, x.lease_renewed_at) AS last_active_at
  FROM (SELECT s.id AS session_id,
               s.last_seen,
               s.last_heartbeat_at,
               s.ended_at,
               s.ended_reason,
               greatest(r.registered_at, r.lease_expires_at - interval '15 minutes') AS lease_renewed_at,
               r.released_at
          FROM sessions.sessions s
          LEFT JOIN workspace.session_registrations r ON r.session_id = s.id) x;
