INSERT INTO memory.standing_lessons_seen AS seen (session_id, first_request_id, lesson_ids)
SELECT s.id, $1, ARRAY(SELECT DISTINCT u.id FROM unnest($3::bigint[]) AS u(id) ORDER BY u.id)
  FROM sessions.sessions s
 WHERE s.session_uuid = $2
    ON CONFLICT (session_id) DO UPDATE
   SET lesson_ids = ARRAY(SELECT DISTINCT u.id
                            FROM unnest(seen.lesson_ids || EXCLUDED.lesson_ids) AS u(id)
                           ORDER BY u.id),
       updated_at = now()
 WHERE NOT (EXCLUDED.lesson_ids <@ seen.lesson_ids)
