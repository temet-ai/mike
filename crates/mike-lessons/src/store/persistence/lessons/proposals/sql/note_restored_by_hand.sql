WITH back AS (
    UPDATE memory.lesson_withdrawals x
       SET restored_at = now(), restored_by = 'person'
      FROM memory.lessons l
      LEFT JOIN memory.lesson_archived_reasons r ON r.id = l.archived_reason_id
     WHERE l.id = x.lesson_id
       AND x.restored_at IS NULL
       AND r.code IS DISTINCT FROM 'correction_withdrawn'
    RETURNING x.lesson_id, x.withdrawn_at
)
UPDATE memory.lesson_refutations f
   SET overruled_at = now()
  FROM back
 WHERE f.lesson_id = back.lesson_id
   AND f.withdrawn_at = back.withdrawn_at
   AND f.overruled_at IS NULL
