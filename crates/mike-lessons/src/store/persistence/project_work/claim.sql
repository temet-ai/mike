WITH pending AS (
    SELECT q.project_id, min(q.since) AS oldest
      FROM state.project_lessons_waiting q
     WHERE q.purpose = $1 AND q.since < $2
       AND (q.refused_until IS NULL OR q.refused_until <= now())
     GROUP BY q.project_id
), due AS (
    SELECT p.id
      FROM pending n
      JOIN projects.projects p ON p.id = n.project_id
      LEFT JOIN state.project_work w ON w.project_id = p.id AND w.purpose = $1
     WHERE p.merged_into_id IS NULL
       AND (w.id IS NULL
            OR (w.closed_at IS NULL AND w.due_at <= now()
                AND (w.expires_at IS NULL OR w.expires_at <= now())))
       AND EXISTS (SELECT 1 FROM state.boots b
                    WHERE b.id = $4 AND b.machine_uuid = $3 AND b.stopped_at IS NULL)
     ORDER BY n.oldest, p.id
     LIMIT $5
       FOR KEY SHARE OF p SKIP LOCKED
)
INSERT INTO state.project_work AS w (project_id, purpose, machine_uuid, boot_id, fence, expires_at)
SELECT d.id, $1, $3, $4, 1, now() + interval '5 minutes' FROM due d ORDER BY d.id
    ON CONFLICT (project_id, purpose) DO UPDATE
   SET machine_uuid = EXCLUDED.machine_uuid, boot_id = EXCLUDED.boot_id, fence = w.fence + 1,
       expires_at = EXCLUDED.expires_at, updated_at = now()
 WHERE w.closed_at IS NULL AND w.due_at <= now()
   AND (w.expires_at IS NULL OR w.expires_at <= now())
RETURNING w.id, w.project_id, w.machine_uuid, w.boot_id, w.fence, w.attempts, w.waits,
          w.refused, w.unanswered
