-- #626 change A: every reader of a session's liveness and end reads this view. It joins the
-- registration row because binaries older than change A write only the registration: a release
-- there ends the session, and a re-registration or lease renewal there reopens it.
-- lease_renewed_at is the later of the registration time and the last renewal (the lease runs
-- 15 minutes past it). When the session's own ended_at is at or after its last activity, that end
-- holds: the view shows it with its own reason, and a release written later (the reaper releasing
-- a registration the lapse sweep already ended) does not replace it. Otherwise the end that holds
-- is a release a binary older than change A wrote after the last activity, and the reason reads
-- 'released'.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE VIEW sessions.session_lifecycle AS
SELECT y.session_id,
       y.lifecycle,
       CASE WHEN y.effective_end IS NULL THEN NULL
            WHEN y.own_end_holds THEN y.own_ended_at
            ELSE y.effective_end END AS ended_at,
       CASE WHEN y.effective_end IS NULL THEN NULL
            WHEN y.own_end_holds THEN y.own_reason
            ELSE 'released' END AS ended_reason,
       y.last_active_at
  FROM (SELECT x.session_id,
               sessions.lifecycle(x.last_seen, x.last_heartbeat_at, x.ended_at,
                                  x.lease_renewed_at, x.released_at) AS lifecycle,
               sessions.effective_end(x.last_seen, x.last_heartbeat_at, x.ended_at,
                                      x.lease_renewed_at, x.released_at) AS effective_end,
               x.ended_at IS NOT NULL
                 AND x.ended_at >= coalesce(greatest(x.last_seen, x.last_heartbeat_at,
                                                     x.lease_renewed_at), '-infinity')
                 AS own_end_holds,
               x.ended_at AS own_ended_at,
               x.ended_reason AS own_reason,
               greatest(x.last_seen, x.last_heartbeat_at, x.lease_renewed_at) AS last_active_at
          FROM (SELECT s.id AS session_id,
               s.last_seen,
               s.last_heartbeat_at,
               s.ended_at,
               s.ended_reason,
               greatest(r.registered_at, r.lease_expires_at - interval '15 minutes') AS lease_renewed_at,
               r.released_at
          FROM sessions.sessions s
          LEFT JOIN workspace.session_registrations r ON r.session_id = s.id) x) y;
