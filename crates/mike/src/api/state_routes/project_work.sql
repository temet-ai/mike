WITH waiting AS (
    SELECT q.purpose, count(*) AS lessons, min(q.since) AS since
      FROM state.project_lessons_waiting q
     WHERE q.project_id = $1
     GROUP BY q.purpose
), work AS (
    SELECT * FROM state.project_work w WHERE w.project_id = $1
)
SELECT purpose, coalesce(q.lessons, 0) AS lessons_waiting, q.since AS waiting_since,
       w.due_at, coalesce(w.attempts, 0) AS attempts, coalesce(w.waits, 0) AS waits,
       w.last_error, w.last_result, w.last_completed_at,
       CASE WHEN w.expires_at > now() THEN m.machine_uuid END AS holder_uuid,
       CASE WHEN w.expires_at > now() THEN m.name END AS holder_name,
       CASE WHEN w.expires_at > now() THEN w.expires_at END AS held_until,
       coalesce(w.refused, '[]') AS refused, coalesce(w.unanswered, '[]') AS unanswered,
       w.closed_at, w.closed_reason
  FROM waiting q
  FULL JOIN work w USING (purpose)
  LEFT JOIN projects.machines m ON m.machine_uuid = w.machine_uuid
 ORDER BY purpose DESC
