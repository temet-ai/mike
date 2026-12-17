WITH picked AS (
    SELECT c.id
      FROM (
        SELECT tu.id, tu.request_id, tu.ord
          FROM requests.requests r
          JOIN tools.uses tu ON tu.request_id = r.id
         WHERE r.session_id = $1 AND tu.session_id = $1
           AND r.completed_at > $5::timestamptz - interval '1 hour' AND r.completed_at <= $3
           AND r.id BETWEEN $4 AND $2
           AND tu.id <> ALL($6::bigint[]) AND tu.id <> ALL($7::bigint[])
        UNION ALL
        SELECT tu.id, tu.request_id, tu.ord FROM tools.uses tu WHERE tu.id = ANY($8::bigint[])
      ) c
     ORDER BY c.request_id, c.ord
     LIMIT 500
)
SELECT tu.id                             AS "id!",
       tu.wire_tool_use_id               AS "tool_id!",
       tu.tool_name                      AS "tool_name!",
       octet_length(tu.input::text)::int AS "input_bytes?",
       tu.ord                            AS "ord!",
       tu.request_id                     AS "request_id!",
       (counted.id IS NOT NULL)          AS "has_result!",
       CASE WHEN counted.id IS NOT NULL THEN res.is_error END      AS "result_is_error?",
       CASE WHEN counted.id IS NOT NULL THEN res.content_bytes END AS "result_content_bytes?",
       tu.operation                      AS "operation?",
       left(COALESCE(tu.input->>'command', tu.input->>'file_path', tu.input->>'notebook_path',
                     tu.input->>'path', tu.input->>'pattern', tu.input->>'url'), 600) AS "target?",
       CASE WHEN counted.id IS NOT NULL THEN
            left(CASE jsonb_typeof(res.content)
                      WHEN 'string' THEN res.content #>> '{}'
                      WHEN 'array' THEN res.content -> 0 ->> 'text'
                 END, 600) END           AS "result_head?"
  FROM picked p
  JOIN tools.uses tu ON tu.id = p.id
  LEFT JOIN tools.results res ON res.tool_use_id = tu.id
  LEFT JOIN requests.requests counted
         ON counted.id = res.request_id AND counted.id <= $2 AND counted.completed_at <= $3
 ORDER BY tu.request_id, tu.ord
