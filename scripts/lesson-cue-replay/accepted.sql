SELECT t.id, s.session_uuid::text AS session, COALESCE(p.merged_into_id, p.id) AS project_id,
       t.start_request_id, t.end_request_id, t.created_at,
       NULL::text AS correction
  FROM memory.operator_turns t
  JOIN sessions.sessions s ON s.id = t.session_id
  JOIN projects.projects p ON p.id = t.project_id
 WHERE t.reaction = 'accepted'
   AND t.tool_call_count > 0
   AND t.created_at >= $1
   AND t.created_at < $2
   AND COALESCE(p.merged_into_id, p.id) = ANY($3::bigint[])
 ORDER BY md5(t.id::text)
 LIMIT $4
