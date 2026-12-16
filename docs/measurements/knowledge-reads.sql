\set ON_ERROR_STOP on
\if :{?build} \else \set build '' \endif
BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY;
SET LOCAL statement_timeout = '20s';
SET LOCAL lock_timeout = '2s';
SET LOCAL TIME ZONE 'UTC';
SELECT now() AS taken_at;

-- Machines whose running mike is the build under test.
SELECT m.name AS machine, left(b.build_sha, 9) AS build, b.started_at
FROM state.boots b JOIN projects.machines m USING (machine_uuid)
WHERE b.stopped_at IS NULL AND b.heartbeat_at >= now() - interval '180 seconds'
  AND starts_with(b.build_sha, :'build')
ORDER BY 1;

-- Counters accumulate. Subtract the earlier run to get the bytes read in between.
WITH running AS (
    SELECT DISTINCT machine_uuid FROM state.boots
    WHERE stopped_at IS NULL AND heartbeat_at >= now() - interval '180 seconds'
      AND starts_with(build_sha, :'build')
), sized AS (
    SELECT w.id, (SELECT sum(split_part(e.value->>'stamp', ':', 3)::bigint)
                  FROM jsonb_each(f.files) e) AS on_disk
    FROM state.knowledge_work w JOIN memory.knowledge_file_state f USING (source_uuid)
    UNION ALL
    SELECT w.id, (SELECT sum(split_part(e.value->>0, ':', 3)::bigint)
                  FROM jsonb_each(w.checkout_cache) e)
    FROM state.knowledge_work w WHERE w.purpose = 'checkout'
)
SELECT m.name AS machine, w.purpose, count(*) AS rows, sum(z.on_disk) AS bytes_on_disk,
       sum(w.body_bytes) AS body_bytes, sum(w.unchanged_bytes) AS unchanged_bytes,
       sum(w.files_checked) AS files_checked, sum(w.updates) AS updates,
       min(w.audit_at) AS next_audit
FROM state.knowledge_work w JOIN running USING (machine_uuid)
JOIN projects.machines m USING (machine_uuid) LEFT JOIN sized z ON z.id = w.id
WHERE w.purpose <> 'catalog' AND NOT w.retired
GROUP BY ROLLUP ((m.name, w.purpose)) ORDER BY 1 NULLS LAST, 2;

-- Every source whose last recorded failure is a missing folder, whether it still waits or not.
-- A claim raises fence alone. A location, owner or specification change raises spec_version too.
SELECT w.id, m.name AS machine, w.due_at = 'infinity' AS waiting, w.attempts, w.fence, w.spec_version,
       w.reason,
       w.verified_at, s.last_failure_at, l.gone_at, s.name, r.effective_root
FROM state.knowledge_work w
JOIN projects.machines m USING (machine_uuid)
JOIN memory.knowledge_sources s USING (source_uuid)
JOIN memory.knowledge_source_roots r USING (source_uuid)
LEFT JOIN projects.locations l ON l.location_uuid = w.location_uuid
WHERE w.machine_uuid IN (SELECT machine_uuid FROM state.boots
        WHERE stopped_at IS NULL AND heartbeat_at >= now() - interval '180 seconds'
          AND starts_with(build_sha, :'build'))
  AND NOT w.retired AND s.last_failure LIKE 'the source root %does not exist%'
ORDER BY w.id;
ROLLBACK;
