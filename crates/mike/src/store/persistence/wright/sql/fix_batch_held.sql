SELECT b.id, b.day, b.branch, b.branches, b.worktree, b.machine_uuid, b.base_sha, b.state,
       b.rounds, b.gate_exit, b.gate_output, b.gate_output_bytes, b.pr_url, b.pushed_sha, b.merge_sha,
       b.reason, b.created_at, b.closed_at, b.landed_at, b.updated_at
  FROM wright.fix_batches b
 WHERE b.state IN ('refused', 'failed')
   AND (b.pr_url IS NOT NULL OR b.pushed_sha IS NOT NULL)
   AND b.machine_uuid IS NOT DISTINCT FROM $1::uuid
   AND b.updated_at < now() - interval '10 minutes'
   AND (EXISTS (SELECT 1 FROM wright.repairs r WHERE r.batch_id = b.id AND r.state = 'batched')
        OR EXISTS (SELECT 1 FROM wright.followups f
                    WHERE f.batch_id = b.id AND f.state IN ('batched', 'fixed')))
 ORDER BY b.day, b.id
