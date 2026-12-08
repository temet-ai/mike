-- #628: the heartbeat rule, written once. One row per machine that has a boot: its newest boot,
-- whether it is beating (a heartbeat under 180 s old) and whether it is stale (it has beaten and
-- stopped). A boot with no heartbeat (an older build) is neither. Reads state.boots only.
CREATE OR REPLACE VIEW state.machine_beat AS
SELECT DISTINCT ON (b.machine_uuid)
       b.machine_uuid,
       b.id AS boot_id,
       b.started_at,
       b.heartbeat_at,
       b.build_sha,
       b.build_version,
       COALESCE(b.heartbeat_at > now() - interval '180 seconds', false) AS beating,
       (b.heartbeat_at IS NOT NULL AND b.heartbeat_at <= now() - interval '180 seconds') AS stale
  FROM state.boots b
 ORDER BY b.machine_uuid, b.started_at DESC, b.id DESC;
