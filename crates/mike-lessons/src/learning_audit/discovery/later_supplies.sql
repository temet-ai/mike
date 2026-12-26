SELECT asked.lesson_id, asked.after_request_id, count(*) AS supplies, count(DISTINCT i.session_id) AS sessions
  FROM unnest($1::bigint[], $2::bigint[], $3::bigint[]) AS asked(lesson_id, session_id, after_request_id)
  -- A check may still be running when another session sees the warning.
  -- With parallel calls in a request, count only receipts after its last observed result.
  JOIN LATERAL (
       SELECT max(a.created_at) AS answered_at
         FROM tools.uses u JOIN tools.results a ON a.tool_use_id = u.id
        WHERE u.request_id = asked.after_request_id AND a.created_at < $4) done ON true
  JOIN memory.supplied_items i ON i.lesson_id = asked.lesson_id
       AND i.item_kind = 'lesson'
       AND i.session_id <> asked.session_id
       AND i.supplied_at > done.answered_at
       AND i.supplied_at < $4
 GROUP BY asked.lesson_id, asked.after_request_id
