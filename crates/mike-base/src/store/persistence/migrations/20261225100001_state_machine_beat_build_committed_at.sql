-- #687: state.machine_beat carries the newest boot's build commit time, appended as the last column.
CREATE OR REPLACE VIEW state.machine_beat AS
SELECT DISTINCT ON (b.machine_uuid)
       b.machine_uuid,
       b.id AS boot_id,
       b.started_at,
       b.heartbeat_at,
       b.build_sha,
       b.build_version,
       COALESCE(b.heartbeat_at > now() - interval '180 seconds', false) AS beating,
       (b.heartbeat_at IS NOT NULL AND b.heartbeat_at <= now() - interval '180 seconds') AS stale,
       b.build_committed_at
  FROM state.boots b
 ORDER BY b.machine_uuid, b.started_at DESC, b.id DESC;
