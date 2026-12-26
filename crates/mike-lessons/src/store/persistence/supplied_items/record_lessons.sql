WITH session AS (
    SELECT s.id, sent.operator_turn_id,
           coalesce(sent_in.began_at, '-infinity'::timestamptz) AS context_began_at
      FROM sessions.sessions s
      LEFT JOIN requests.requests sent ON sent.id = $1
      LEFT JOIN LATERAL (
           SELECT c.began_at
             FROM state.session_contexts c
            WHERE c.session_id = s.id
              AND c.began_at <= sent.created_at
            ORDER BY c.began_at DESC, c.id DESC
            LIMIT 1) sent_in ON true
     WHERE s.session_uuid = $5
)
INSERT INTO memory.supplied_items
       (session_id, request_id, item_kind, lesson_id, route, score, chance, item_text,
        chosen_by, situation_score, use_probability, fan, calibration_id,
        matched_by_words)
SELECT s.id, $1, 'lesson', l.id, u.route, u.score, 1.0, l.text, u.chosen_by, u.situation_score,
       u.use_probability, u.fan, u.calibration_id, u.matched_by_words
  FROM UNNEST($2::bigint[], $3::text[], $4::float8[], $7::text[], $8::float8[],
              $9::float8[], $10::integer[], $11::bigint[], $12::boolean[], $13::integer[])
       AS u(lesson_id, route, score, chosen_by, situation_score, use_probability, fan,
            calibration_id, matched_by_words, supplies)
  JOIN memory.lessons l ON l.id = u.lesson_id
 CROSS JOIN session s
 CROSS JOIN LATERAL (
       SELECT count(*) FILTER (WHERE seen.request_id = $1) AS on_this_request,
              count(*) FILTER (WHERE carrier.operator_turn_id = s.operator_turn_id) AS in_turn,
              count(*) FILTER (WHERE seen.supplied_at >= s.context_began_at) AS in_context
         FROM memory.supplied_items seen
         JOIN requests.requests carrier ON carrier.id = seen.request_id
        WHERE seen.session_id = s.id
          AND seen.lesson_id = l.id
          AND seen.route = u.route) seen
 WHERE seen.on_this_request = 0
   AND (u.route = 'proxy'
        OR (seen.in_turn = 0
            AND ($6::bool OR seen.in_context < coalesce(u.supplies, 1))))
