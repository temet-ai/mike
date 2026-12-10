SELECT r.operator_turn_id AS "turn_id!", u.tool_name, u.file_path,
       left(coalesce(named.arg, first_string.arg), 400) AS arg
  FROM requests.requests r
  JOIN tools.uses u ON u.request_id = r.id
  CROSS JOIN LATERAL (
      SELECT coalesce(u.input->>'command', u.input->>'file_path', u.input->>'notebook_path',
                      u.input->>'path', u.input->>'pattern', u.input->>'description',
                      u.input->>'skill', u.input->>'query', u.input->>'question',
                      u.input->>'url', u.input->>'prompt') AS arg
  ) named
  LEFT JOIN LATERAL (
      SELECT left(e.value #>> '{}', 400) AS arg
        FROM jsonb_each(CASE WHEN named.arg IS NULL AND jsonb_typeof(u.input) = 'object'
                             THEN u.input ELSE '{}'::jsonb END) e
       WHERE jsonb_typeof(e.value) = 'string'
       ORDER BY e.key
       LIMIT 1
  ) first_string ON true
 WHERE r.operator_turn_id = ANY($1::bigint[])
 ORDER BY r.operator_turn_id, r.id, u.ord
