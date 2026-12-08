-- #629: each worker role's status, from its lease (llm.worker_leases), the holder's loop record
-- (state.workers), whether the holder is up (state.machine_now) and the roles each live build
-- knows (state.boots.known_roles of the newest boot). A record is alive when it was written in the
-- holder's newest boot and within twice its record interval. The lease is fresh within the
-- record's lease timeout, or the 180 s floor of worker_leases::lease_timeout with no record.
-- The first matching rule wins: retired, holder_down, build_predates_state, stopped, off,
-- quiet_on_schedule, running. Known roles with no lease row read off when every alive record
-- for the role on an up machine is switched off, and held_by_nobody otherwise.
CREATE OR REPLACE VIEW state.worker_roles AS
WITH machines AS MATERIALIZED (
    SELECT n.machine_uuid, COALESCE(n.up, false) AS up, n.boot_id, b.known_roles
      FROM state.machine_now n
      LEFT JOIN state.boots b ON b.id = n.boot_id
),
known AS MATERIALIZED (
    SELECT DISTINCT k.role
      FROM machines m
     CROSS JOIN LATERAL unnest(m.known_roles) AS k(role)
     WHERE m.up
),
records AS MATERIALIZED (
    SELECT w.machine_uuid, w.worker, w.role, w.last_skip, w.quiet_until, w.lease_timeout_secs,
           w.updated_at, m.up,
           (w.boot_id IS NOT DISTINCT FROM m.boot_id AND m.boot_id IS NOT NULL
            AND w.updated_at > now() - make_interval(secs => 2 * w.record_interval_secs)) AS alive
      FROM state.workers w
      JOIN machines m ON m.machine_uuid = w.machine_uuid
     WHERE w.role IS NOT NULL
)
SELECT l.role,
       l.machine_uuid AS holder_machine,
       l.heartbeat_at,
       EXTRACT(EPOCH FROM now() - l.heartbeat_at)::float8 AS heartbeat_age_secs,
       l.heartbeat_at > now() - make_interval(secs => COALESCE(r.lease_timeout_secs, 180))
           AS lease_fresh,
       CASE
           WHEN EXISTS (SELECT 1 FROM machines a WHERE a.up AND a.known_roles IS NOT NULL)
                AND NOT EXISTS (SELECT 1 FROM known k WHERE k.role = l.role) THEN 'retired'
           WHEN NOT COALESCE(m.up, false) THEN 'holder_down'
           WHEN m.known_roles IS NULL THEN 'build_predates_state'
           WHEN NOT COALESCE(r.alive, false) THEN 'stopped'
           WHEN r.last_skip IN ('toggle_off', 'disabled_setting') THEN 'off'
           WHEN r.quiet_until > now() THEN 'quiet_on_schedule'
           ELSE 'running'
       END AS status,
       r.worker,
       r.last_skip,
       r.quiet_until
  FROM llm.worker_leases l
  LEFT JOIN machines m ON m.machine_uuid = l.machine_uuid
  LEFT JOIN LATERAL (
       SELECT x.worker, x.last_skip, x.quiet_until, x.lease_timeout_secs, x.alive
         FROM records x
        WHERE x.machine_uuid = l.machine_uuid AND x.role = l.role
        ORDER BY x.alive DESC, x.updated_at DESC
        LIMIT 1
       ) r ON true
UNION ALL
SELECT k.role,
       NULL::uuid,
       NULL::timestamptz,
       NULL::float8,
       false,
       CASE
           WHEN EXISTS (SELECT 1 FROM records x WHERE x.role = k.role AND x.up AND x.alive)
                AND NOT EXISTS (SELECT 1 FROM records x
                                 WHERE x.role = k.role AND x.up AND x.alive
                                   AND x.last_skip IS DISTINCT FROM 'toggle_off'
                                   AND x.last_skip IS DISTINCT FROM 'disabled_setting')
           THEN 'off'
           ELSE 'held_by_nobody'
       END,
       NULL::text,
       NULL::text,
       NULL::timestamptz
  FROM known k
 WHERE NOT EXISTS (SELECT 1 FROM llm.worker_leases l WHERE l.role = k.role);
