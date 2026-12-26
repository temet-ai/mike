SELECT l.id, l.session_id, l.text, coalesce(l.request_id, t.end_request_id) AS saved_request_id
  FROM unnest($1::bigint[], $2::timestamptz[]) AS span(session_id, until)
  JOIN memory.lessons l ON l.session_id = span.session_id AND l.created_at < span.until
  LEFT JOIN memory.operator_turns t ON t.id = l.source_turn_id
 ORDER BY l.id
