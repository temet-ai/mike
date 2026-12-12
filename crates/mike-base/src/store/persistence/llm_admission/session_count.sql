SELECT count(*) AS "calls!"
  FROM llm.call_attempts
 WHERE session_id = $1 AND created_at > now() - interval '24 hours'
   AND (actor IS NULL OR actor <> ALL($2::text[]))
