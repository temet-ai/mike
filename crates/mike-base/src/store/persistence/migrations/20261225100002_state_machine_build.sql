-- #687: the build rule, written once. The newest build is the ranked build (one with a commit time)
-- with the latest commit time among beating machines. A machine is behind while such a build exists
-- and its own newest boot is unranked or has an older commit time. A behind machine holds no worker
-- role, and other machines take its leases as they take a down machine's.
CREATE OR REPLACE VIEW state.machine_build AS
WITH newest AS (
    SELECT n.build_sha, n.build_committed_at
      FROM state.machine_beat n
     WHERE n.beating AND n.build_committed_at IS NOT NULL
     ORDER BY n.build_committed_at DESC, n.boot_id DESC
     LIMIT 1
)
SELECT b.machine_uuid,
       b.build_sha,
       b.build_committed_at,
       newest.build_sha AS newest_build_sha,
       (newest.build_committed_at IS NOT NULL
        AND (b.build_committed_at IS NULL OR b.build_committed_at < newest.build_committed_at)) AS behind
  FROM state.machine_beat b
  LEFT JOIN newest ON true;
