WITH numbered AS (
    SELECT u.id, row_number() OVER (ORDER BY u.request_id, u.ord) AS place, count(*) OVER () AS steps
      FROM tools.uses u
     WHERE u.request_id = ANY($1::bigint[])
       AND u.session_id = $2::bigint
       AND (u.tool_name IN ('Bash', 'TaskOutput', 'BashOutput', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit')
            OR (u.tool_name = 'Read' AND u.file_path ~ '\.(output|log)$'))
)
SELECT u.tool_name AS tool,
       left(concat_ws(E'\n',
            CASE WHEN u.input ->> 'dangerouslyDisableSandbox' = 'true'
                 THEN 'dangerouslyDisableSandbox: true' END,
            u.input ->> 'command',
            u.file_path,
            left(u.input ->> 'old_string', 3000),
            left(COALESCE(u.input ->> 'new_string', u.input ->> 'new_source',
                          u.input ->> 'content', u.input ->> 'edits'), 3000)), 8000) AS input,
       COALESCE(CASE WHEN length(said.whole) <= 8000 THEN said.whole
                     ELSE left(said.whole, 3000) || E'\n[...]\n' || right(said.whole, 5000) END, '') AS output,
       COALESCE(r.is_error, false) AS failed
  FROM numbered n
  JOIN tools.uses u ON u.id = n.id
  LEFT JOIN tools.results r ON r.tool_use_id = u.id
  LEFT JOIN LATERAL (
       SELECT CASE jsonb_typeof(r.content)
              WHEN 'array' THEN (SELECT string_agg(block ->> 'text', E'\n')
                                   FROM jsonb_array_elements(r.content) block)
              ELSE r.content #>> '{}' END AS whole
       OFFSET 0) said ON true
 WHERE n.place <= $3::bigint OR n.place > n.steps - $4::bigint
 ORDER BY n.place
