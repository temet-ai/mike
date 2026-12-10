-- #687: machine state says when a machine is behind and which build is newer, from
-- state.machine_build. The new columns are appended so state.worker_roles, state.mike_now and the
-- wright views that depend on this view keep every column in its place.
CREATE OR REPLACE VIEW state.machine_now AS
SELECT m.machine_uuid,
       m.name,
       m.name_source,
       m.host_name,
       m.version,
       b.boot_id,
       b.build_sha,
       b.build_version,
       b.started_at,
       b.heartbeat_at,
       EXTRACT(EPOCH FROM now() - b.heartbeat_at)::float8 AS heartbeat_age_secs,
       COALESCE(b.beating, false) AS up,
       CASE WHEN b.beating THEN 'heartbeat' ELSE 'down' END AS up_basis,
       EXISTS (SELECT 1 FROM projects.machine_capabilities k
                WHERE k.machine_uuid = m.machine_uuid AND k.capability LIKE 'provider:%') AS caps_known,
       COALESCE((SELECT jsonb_object_agg(k.capability, jsonb_build_object(
                            'ok', k.ok, 'detail', k.detail,
                            'checked_at', k.checked_at, 'since', k.since))
                   FROM projects.machine_capabilities k
                  WHERE k.machine_uuid = m.machine_uuid), '{}'::jsonb) AS capabilities,
       COALESCE((SELECT array_agg(l.role ORDER BY l.role)
                   FROM llm.worker_leases l
                  WHERE l.machine_uuid = m.machine_uuid), '{}'::text[]) AS roles,
       m.sidecar_version,
       m.sidecar_seen_at,
       COALESCE(m.sidecar_seen_at > now() - interval '120 seconds', false) AS sidecar_up,
       b.build_committed_at,
       COALESCE(mb.behind, false) AS behind,
       mb.newest_build_sha
  FROM projects.machines m
  LEFT JOIN state.machine_beat b ON b.machine_uuid = m.machine_uuid
  LEFT JOIN state.machine_build mb ON mb.machine_uuid = m.machine_uuid;
