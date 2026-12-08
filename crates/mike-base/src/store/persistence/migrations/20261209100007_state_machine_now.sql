-- #628: every machine as it is now: its name, build and boot, whether it is up and on what basis,
-- what it can run, the roles it holds and its sidecar. Up comes from the heartbeat
-- (state.machine_beat). A machine whose newest boot has no heartbeat runs a build older than #628:
-- it counts as up while it renewed a lease in the last 180 s ('lease') or wrote an llm.calls row in
-- the last 15 minutes ('calls'). That llm.calls read is reached only for such a machine; the
-- follow-up removes both once every machine runs #628.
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
       u.up_basis <> 'down' AS up,
       u.up_basis,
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
       COALESCE(m.sidecar_seen_at > now() - interval '120 seconds', false) AS sidecar_up
  FROM projects.machines m
  LEFT JOIN state.machine_beat b ON b.machine_uuid = m.machine_uuid
 CROSS JOIN LATERAL (
       SELECT CASE
                WHEN b.heartbeat_at IS NOT NULL THEN
                     CASE WHEN b.beating THEN 'heartbeat' ELSE 'down' END
                WHEN EXISTS (SELECT 1 FROM llm.worker_leases l
                              WHERE l.machine_uuid = m.machine_uuid
                                AND l.heartbeat_at > now() - interval '180 seconds') THEN 'lease'
                WHEN EXISTS (SELECT 1 FROM llm.calls c
                              WHERE c.created_at > now() - interval '15 minutes'
                                AND c.machine_uuid = m.machine_uuid) THEN 'calls'
                ELSE 'down'
              END AS up_basis
       ) u;
