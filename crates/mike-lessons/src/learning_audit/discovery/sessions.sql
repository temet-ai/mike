SELECT u.session_id
  FROM tools.uses u
 -- One day before the window as well: a call made late in the last window can be answered in this one.
 WHERE u.created_at >= $1::timestamptz - interval '1 day' AND u.created_at < $2::timestamptz
   AND u.tool_name IN ('Bash', 'Edit', 'Write', 'MultiEdit', 'NotebookEdit')
 UNION
SELECT v.session_id
  FROM memory.turn_verdicts v
 WHERE v.created_at >= $1::timestamptz AND v.created_at < $2::timestamptz AND v.projected
 ORDER BY session_id
