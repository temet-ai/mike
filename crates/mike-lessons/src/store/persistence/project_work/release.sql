WITH waiting AS (
    SELECT q.lesson_id, q.revision
      FROM state.project_lessons_waiting q
      JOIN state.project_work w ON w.project_id = q.project_id AND w.purpose = q.purpose
     WHERE w.id = $1
), refused AS (
    SELECT coalesce(jsonb_agg(r.item ORDER BY r.n), '[]') AS items
      FROM jsonb_array_elements($6::jsonb) WITH ORDINALITY AS r(item, n)
      JOIN waiting q ON q.lesson_id = (r.item ->> 'lesson_id')::bigint
                    AND q.revision = (r.item ->> 'revision')::int
), unanswered AS (
    SELECT coalesce(jsonb_agg(u.item ORDER BY u.n), '[]') AS items
      FROM jsonb_array_elements($7::jsonb) WITH ORDINALITY AS u(item, n)
      JOIN waiting q ON q.lesson_id = (u.item ->> 'lesson_id')::bigint
)
UPDATE state.project_work w
   SET due_at = now() + make_interval(secs => $3::float8), attempts = $4, waits = $5,
       refused = refused.items, unanswered = unanswered.items,
       last_error = $8, last_result = coalesce($9, w.last_result),
       last_completed_at = CASE WHEN $8::text IS NULL THEN now() ELSE w.last_completed_at END,
       machine_uuid = NULL, boot_id = NULL, expires_at = NULL, updated_at = now()
  FROM refused, unanswered
 WHERE w.id = $1 AND w.fence = $2
