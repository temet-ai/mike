SELECT b.id, b.day, b.branch, b.branches, b.worktree, b.machine_uuid, b.base_sha, b.state,
       b.rounds, b.gate_exit, b.gate_output, b.gate_output_bytes, b.pr_url, b.pushed_sha, b.merge_sha,
       b.reason, b.created_at, b.closed_at, b.landed_at, b.updated_at
  FROM wright.fix_batches b
 WHERE b.state IN ('refused', 'failed')
   AND (b.pr_url IS NOT NULL OR b.pushed_sha IS NOT NULL)
   AND b.machine_uuid IS NOT DISTINCT FROM $1::uuid
   AND b.updated_at < now() - interval '10 minutes'
   AND b.pull_ended_at IS NULL
 ORDER BY b.day, b.id
