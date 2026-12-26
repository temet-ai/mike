SELECT e.id AS event_id, e.query AS query, e.kind_filter,
       e.used_references AS used_references, e.returned AS returned,
       t.user_prompt AS turn_prompt,
       p.id AS project_id, p.project_uuid AS project_uuid,
       e.session_id, e.request_id
  FROM memory.search_events e
  JOIN sessions.sessions s ON s.id = e.session_id
  JOIN projects.projects p ON p.id = s.project_id
  LEFT JOIN requests.requests r ON r.id = e.request_id
  LEFT JOIN memory.operator_turns t ON t.id = r.operator_turn_id
 WHERE e.tool = 'search_project_knowledge'
   AND e.used_final_at IS NOT NULL
   AND btrim(e.query) <> ''
   AND NOT EXISTS (SELECT 1 FROM memory.search_grades g
                    WHERE g.event_id = e.id AND g.grader >= $2)
 ORDER BY e.id
 LIMIT $1
