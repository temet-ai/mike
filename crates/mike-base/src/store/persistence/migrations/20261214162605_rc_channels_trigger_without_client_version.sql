-- #626 change B: the channel update trigger stops naming remote_control.channels.client_version, so
-- change C (#721) can drop the column. The client's version is on the session row
-- (sessions.sessions.client_version) since change A; the channel touch no longer writes it.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE TRIGGER trg_rc_channels_row_changed_update
AFTER UPDATE OF cse_id, local_session_uuid, session_id,
                last_heartbeat_at, last_heartbeat_interval_seconds
ON remote_control.channels
FOR EACH ROW
WHEN ((OLD.cse_id, OLD.local_session_uuid, OLD.session_id)
      IS DISTINCT FROM
      (NEW.cse_id, NEW.local_session_uuid, NEW.session_id)
      OR (NEW.local_session_uuid IS NOT NULL
          AND (OLD.last_heartbeat_at, OLD.last_heartbeat_interval_seconds)
              IS DISTINCT FROM
              (NEW.last_heartbeat_at, NEW.last_heartbeat_interval_seconds)
          AND (OLD.last_heartbeat_at IS NULL
               OR OLD.last_heartbeat_at < now() - make_interval(
                      secs => 3 * GREATEST(COALESCE(OLD.last_heartbeat_interval_seconds, 20), 20) - 2))))
EXECUTE FUNCTION mike.notify_row_changed_remote_control_channels();
