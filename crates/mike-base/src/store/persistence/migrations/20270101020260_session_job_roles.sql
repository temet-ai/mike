-- A role whose work runs as jobs of each session has no lease to keep, so it is judged by each worker
-- the current boot of an up machine expects for it, also one that has written no record (#1182).
-- Until now the lease a retired worker left behind made such a role read lease_expired for ever.
-- The list repeats the session_job: workers of serve/worker_specs.rs that have a role; a test
-- compares the two.
SET LOCAL lock_timeout = '2s';

CREATE VIEW state.session_job_roles (worker, role) AS
VALUES ('session_job:steering_intake', 'steerer'),
       ('session_job:fleet_steerer', 'steerer');

CREATE OR REPLACE VIEW state.worker_roles AS
WITH machines AS MATERIALIZED (
    SELECT n.machine_uuid, COALESCE(n.up, false) AS up, n.boot_id, b.known_roles, b.expected_workers
      FROM state.machine_now n
      LEFT JOIN state.boots b ON b.id = n.boot_id
),
known AS MATERIALIZED (
    SELECT DISTINCT k.role
      FROM machines m
     CROSS JOIN LATERAL unnest(m.known_roles) AS k(role)
     WHERE m.up
),
expected AS MATERIALIZED (
    SELECT DISTINCT j.role, j.worker
      FROM machines m
     CROSS JOIN LATERAL unnest(m.expected_workers) AS e(worker)
      JOIN state.session_job_roles j ON j.worker = e.worker
     WHERE m.up
),
records AS MATERIALIZED (
    SELECT w.machine_uuid, w.worker, w.role, w.last_skip, w.quiet_until, w.lease_timeout_secs,
           w.updated_at, m.up, w.last_result,
           CASE WHEN w.last_skip IS NOT NULL THEN w.skip_detail END AS skip_detail,
           max(w.last_useful_at) OVER (PARTITION BY w.role) AS last_useful_at,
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
           WHEN NOT (l.heartbeat_at > now() - make_interval(secs => COALESCE(r.lease_timeout_secs, 180))) THEN 'lease_expired'
           WHEN r.last_skip = 'usage_limited' THEN 'quota_wait'
           WHEN r.last_skip IN ('lease_held_elsewhere', 'cannot_serve', 'machine_fenced', 'newer_build', 'state_unavailable', 'no_persistence') THEN 'not_admitted'
           ELSE 'running'
       END AS status,
       r.worker,
       r.last_skip,
       r.quiet_until,
       r.skip_detail,
       r.last_result,
       r.last_useful_at
  FROM llm.worker_leases l
  LEFT JOIN machines m ON m.machine_uuid = l.machine_uuid
  LEFT JOIN LATERAL (
       SELECT x.worker, x.last_skip, x.quiet_until, x.lease_timeout_secs, x.alive, x.skip_detail,
              x.last_result, x.last_useful_at
         FROM records x
        WHERE x.machine_uuid = l.machine_uuid AND x.role = l.role
        ORDER BY x.alive DESC, x.updated_at DESC
        LIMIT 1
       ) r ON true
 WHERE NOT EXISTS (SELECT 1 FROM expected e WHERE e.role = l.role)
UNION ALL
SELECT k.role,
       NULL::uuid,
       NULL::timestamptz,
       NULL::float8,
       false,
       CASE
           WHEN a.all_off THEN 'off'
           WHEN a.all_quiet THEN 'quiet_on_schedule'
           WHEN a.all_quota THEN 'quota_wait'
           WHEN a.all_refused THEN 'not_admitted'
           ELSE 'held_by_nobody'
       END,
       r.worker,
       r.last_skip,
       r.quiet_until,
       r.skip_detail,
       r.last_result,
       r.last_useful_at
  FROM known k
  LEFT JOIN LATERAL (
       SELECT bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting'), false)) AS all_off,
              bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting'), false)
                       OR COALESCE(x.quiet_until > now(), false)) AS all_quiet,
              bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting', 'usage_limited'), false)) AS all_quota,
              bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting', 'usage_limited',
                  'lease_held_elsewhere', 'cannot_serve', 'machine_fenced', 'newer_build',
                  'state_unavailable', 'no_persistence'), false)) AS all_refused
         FROM records x
        WHERE x.role = k.role AND x.up AND x.alive
       ) a ON true
  LEFT JOIN LATERAL (
       SELECT x.worker, x.last_skip, x.quiet_until, x.skip_detail, x.last_result, x.last_useful_at
         FROM records x
        WHERE x.role = k.role AND x.up AND x.alive
        ORDER BY COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting'), false),
                 COALESCE(x.last_skip, 'lease_held_elsewhere') = 'lease_held_elsewhere',
                 x.updated_at DESC, x.worker
        LIMIT 1
       ) r ON true
 WHERE NOT EXISTS (SELECT 1 FROM llm.worker_leases l WHERE l.role = k.role)
   AND NOT EXISTS (SELECT 1 FROM expected e WHERE e.role = k.role)
UNION ALL
SELECT j.role,
       NULL::uuid,
       NULL::timestamptz,
       NULL::float8,
       false,
       j.status,
       j.worker,
       j.last_skip,
       j.quiet_until,
       j.skip_detail,
       j.last_result,
       u.last_useful_at
  FROM (
       SELECT DISTINCT ON (w.role) w.*
         FROM (
              SELECT e.role, e.worker,
                     CASE
                         WHEN a.alive_records = 0 THEN 'stopped'
                         WHEN a.all_off THEN 'off'
                         WHEN a.all_quiet THEN 'quiet_on_schedule'
                         WHEN a.all_quota THEN 'quota_wait'
                         WHEN a.all_refused THEN 'not_admitted'
                         ELSE 'running'
                     END AS status,
                     r.last_skip, r.quiet_until, r.skip_detail, r.last_result
                FROM expected e
                LEFT JOIN LATERAL (
                     SELECT count(*) AS alive_records,
                            bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting'), false)) AS all_off,
                            bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting'), false)
                                     OR COALESCE(x.quiet_until > now(), false)) AS all_quiet,
                            bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting', 'usage_limited'), false)) AS all_quota,
                            bool_and(COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting', 'usage_limited',
                                'lease_held_elsewhere', 'cannot_serve', 'machine_fenced', 'newer_build',
                                'state_unavailable', 'no_persistence'), false)) AS all_refused
                       FROM records x
                      WHERE x.worker = e.worker AND x.up AND x.alive
                     ) a ON true
                LEFT JOIN LATERAL (
                     SELECT x.last_skip, x.quiet_until, x.skip_detail, x.last_result
                       FROM records x
                      WHERE x.worker = e.worker AND x.up AND x.alive
                      ORDER BY COALESCE(x.last_skip IN ('toggle_off', 'disabled_setting'), false),
                               COALESCE(x.last_skip, 'lease_held_elsewhere') = 'lease_held_elsewhere',
                               x.updated_at DESC
                      LIMIT 1
                     ) r ON true
              ) w
        ORDER BY w.role,
                 array_position(ARRAY['stopped', 'not_admitted', 'quota_wait', 'running',
                                      'quiet_on_schedule', 'off'], w.status),
                 w.worker
       ) j
  LEFT JOIN (
       SELECT x.role, max(x.last_useful_at) AS last_useful_at
         FROM records x
        GROUP BY x.role
       ) u ON u.role = j.role;
