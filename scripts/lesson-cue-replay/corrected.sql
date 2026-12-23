SELECT t.id, s.session_uuid::text AS session, COALESCE(p.merged_into_id, p.id) AS project_id,
       t.start_request_id, t.end_request_id, t.created_at,
       n.user_prompt AS correction
  FROM memory.operator_turns t
  JOIN memory.turn_facts f ON f.operator_turn_id = t.id
  JOIN memory.operator_turns n ON n.id = f.next_genuine_turn_id
  JOIN sessions.sessions s ON s.id = t.session_id
  JOIN projects.projects p ON p.id = t.project_id
 WHERE t.reaction = 'corrected'
   AND t.created_at >= $1
   AND t.created_at < $2
   AND n.user_prompt <> ''
 ORDER BY t.id
