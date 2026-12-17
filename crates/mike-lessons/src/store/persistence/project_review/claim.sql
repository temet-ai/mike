WITH rows AS (
    SELECT min(w.read_judged_at) AS oldest
      FROM state.project_work w
     WHERE w.purpose = 'memory_review' AND w.closed_at IS NULL
), behind AS (
    SELECT min(e.judged_at) AS oldest FROM state.project_review_exceptions e WHERE e.unread
), waiting AS (
    SELECT q.project_id, min(q.judged_at) AS oldest
      FROM state.project_verdicts_waiting q
     WHERE q.judged_at >= (SELECT least(now() - interval '24 hours', r.oldest, b.oldest)
                             FROM rows r, behind b)
     GROUP BY q.project_id
    HAVING count(*) >= $3
), due AS (
    SELECT p.id
      FROM waiting n
      JOIN projects.projects p ON p.id = n.project_id
      LEFT JOIN state.project_work w ON w.project_id = p.id AND w.purpose = 'memory_review'
     WHERE p.merged_into_id IS NULL
       AND (w.id IS NULL
            OR (w.closed_at IS NULL AND w.due_at <= now()
                AND (w.expires_at IS NULL OR w.expires_at <= now())))
       AND EXISTS (SELECT 1 FROM state.boots b
                    WHERE b.id = $2 AND b.machine_uuid = $1 AND b.stopped_at IS NULL)
     ORDER BY n.oldest, p.id
     LIMIT 1
       FOR KEY SHARE OF p SKIP LOCKED
)
INSERT INTO state.project_work AS w
       (project_id, purpose, machine_uuid, boot_id, fence, expires_at, read_judged_at, read_item_id)
SELECT d.id, 'memory_review', $1, $2, 1, now() + interval '5 minutes', now() - interval '24 hours', 0
  FROM due d
    ON CONFLICT (project_id, purpose) DO UPDATE
   SET machine_uuid = EXCLUDED.machine_uuid, boot_id = EXCLUDED.boot_id, fence = w.fence + 1,
       expires_at = EXCLUDED.expires_at, updated_at = now()
 WHERE w.closed_at IS NULL AND w.due_at <= now()
   AND (w.expires_at IS NULL OR w.expires_at <= now())
RETURNING w.id, w.project_id, w.machine_uuid, w.boot_id, w.fence, w.attempts, w.waits,
          w.refused, w.unanswered, w.read_judged_at, w.read_item_id
