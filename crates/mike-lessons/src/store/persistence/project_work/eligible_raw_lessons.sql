SELECT l.id, l.revision, l.text, l.agent_id
  FROM state.project_lessons_waiting q
  JOIN memory.lessons l ON l.id = q.lesson_id
 WHERE q.purpose = 'raw_to_daily' AND q.project_id = $1
   AND (q.refused_until IS NULL OR q.refused_until <= now())
 ORDER BY q.tried_at NULLS FIRST, q.since, q.lesson_id
 LIMIT $2
