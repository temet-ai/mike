WITH back AS (
    SELECT l.id, x.stage_id
      FROM memory.lesson_withdrawals x
      JOIN memory.lessons l ON l.id = x.lesson_id
      JOIN memory.lesson_archived_reasons r
        ON r.id = l.archived_reason_id AND r.code = 'correction_withdrawn'
     WHERE x.restored_at IS NULL
       AND EXISTS (SELECT 1
                     FROM memory.lesson_proposal_evidence e
                     LEFT JOIN memory.refuted_lesson_evidence_v v ON v.evidence_id = e.id
                    WHERE e.lesson_id = l.id AND v.evidence_id IS NULL)
       FOR UPDATE OF l
), marked AS (
    UPDATE memory.lesson_withdrawals x
       SET restored_at = now(), restored_by = 'mike'
      FROM back
     WHERE x.lesson_id = back.id
)
UPDATE memory.lessons l
   SET stage_id = b.stage_id, archived_at = NULL, archived_reason_id = NULL
  FROM back b
 WHERE l.id = b.id
