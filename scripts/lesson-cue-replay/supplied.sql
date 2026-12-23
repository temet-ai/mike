WITH pair AS (
    SELECT u.turn_id, u.lesson_id, t.session_id, t.start_request_id, t.created_at AS asked_at,
           COALESCE(u.mistake_request, t.end_request_id) AS last_request_id
      FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u(turn_id, lesson_id, mistake_request)
      JOIN memory.operator_turns t ON t.id = u.turn_id
), given AS (
    SELECT pair.turn_id, pair.lesson_id, i.route, i.request_id <= pair.start_request_id AS with_prompt
      FROM pair
      JOIN memory.supplied_items i
        ON i.session_id = pair.session_id
       AND i.lesson_id = pair.lesson_id
       AND i.request_id <= pair.last_request_id
    UNION ALL
    SELECT pair.turn_id, pair.lesson_id, 'standing', seen.first_request_id <= pair.start_request_id
      FROM pair
      JOIN memory.standing_lessons_seen seen
        ON seen.session_id = pair.session_id
       AND pair.lesson_id = ANY(seen.lesson_ids)
       AND seen.first_request_id <= pair.last_request_id
      LEFT JOIN memory.lesson_routes standing
        ON standing.lesson_id = pair.lesson_id
       AND standing.route = 'standing'
     WHERE seen.updated_at = seen.seen_at
        OR seen.updated_at <= pair.asked_at
        OR standing.decided_at <= pair.asked_at
)
SELECT turn_id, lesson_id, route, bool_or(with_prompt) AS with_prompt
  FROM given
 GROUP BY turn_id, lesson_id, route
 ORDER BY turn_id, lesson_id, route
