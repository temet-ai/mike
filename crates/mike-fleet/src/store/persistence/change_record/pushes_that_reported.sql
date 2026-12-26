SELECT u.session_id,
       u.id AS tool_use_id,
       u.created_at AS started,
       r.created_at AS finished
  FROM tools.uses u
  JOIN tools.results r ON r.tool_use_id = u.id
 WHERE u.tool_name = 'Bash'
   AND u.created_at >= $2::timestamptz - interval '1 hour'
   AND u.created_at <= $3
   AND strpos(u.input ->> 'command', 'push') > 0
   AND r.created_at >= $2::timestamptz - interval '1 second'
   AND r.created_at <= $3
   AND r.is_error IS NOT TRUE
   AND strpos(r.content::text, $1) > 0
   AND r.content::text ~ ('(\.\.\.?' || $1 || '[0-9a-f]* +|\* \[new branch\] +)[^ ]+ -> (?!origin/)')
 ORDER BY r.created_at, u.id
