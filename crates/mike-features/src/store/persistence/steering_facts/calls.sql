WITH k AS (
    SELECT turn_id, as_of FROM unnest($1::bigint[], $2::timestamptz[]) AS k(turn_id, as_of)
),
span AS (
    SELECT k.turn_id, k.as_of, t.id AS span_turn_id
      FROM k
      JOIN memory.operator_turns o ON o.id = k.turn_id
     CROSS JOIN LATERAL (
           SELECT coalesce(max(a.id), k.turn_id) AS anchor
             FROM memory.operator_turns a
            WHERE a.session_id = o.session_id
              AND a.id <= k.turn_id
              AND (a.opened_by IS NULL OR a.opened_by = 'operator')
       ) ask
      JOIN memory.operator_turns t
        ON t.session_id = o.session_id AND t.id BETWEEN ask.anchor AND k.turn_id
)
SELECT span.turn_id AS "turn_id!", u.id AS "use_id!", u.created_at AS "at!", u.tool_name AS "tool_name!",
       coalesce(u.input, '{}'::jsonb) AS "input!",
       (r.id IS NOT NULL) AS "has_result!"
  FROM span
  JOIN requests.requests q ON q.operator_turn_id = span.span_turn_id
  JOIN tools.uses u ON u.request_id = q.id AND u.created_at <= span.as_of
  LEFT JOIN tools.results r ON r.tool_use_id = u.id AND r.created_at <= span.as_of
 ORDER BY span.turn_id, u.created_at, u.request_id, u.ord
