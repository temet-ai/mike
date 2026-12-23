SELECT t.id, s.session_uuid::text AS session, COALESCE(p.merged_into_id, p.id) AS project_id,
       t.start_request_id, t.end_request_id, t.created_at,
       NULL::text AS correction
  FROM memory.operator_turns t
  JOIN sessions.sessions s ON s.id = t.session_id
  JOIN projects.projects p ON p.id = t.project_id
 WHERE t.id = ANY($1::bigint[])
 ORDER BY t.id
