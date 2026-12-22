SELECT page.turn_id AS "turn_id!",
       s.session_uuid AS session_id,
       s.title AS session_title,
       page.project_id AS "project_id!",
       p.project_path,
       page.at AS "at!",
       r.last_user_message AS opening,
       page.whole_turn AS "missing!"
  FROM (SELECT t.id AS turn_id,
               t.session_id,
               t.project_id,
               t.start_request_id,
               t.created_at AS at,
               t.final_assistant_text AS whole_turn
          FROM memory.turn_facts f
          JOIN memory.operator_turns t ON t.id = f.operator_turn_id
         WHERE f.finish_check = 'found'
           AND t.created_at >= $1
           AND t.created_at < $2
           AND ($3::bigint IS NULL OR t.project_id = $3)
           AND ($4::bigint IS NULL OR (t.created_at, t.id) < (
                SELECT b.created_at, b.id FROM memory.operator_turns b WHERE b.id = $4))
         ORDER BY t.created_at DESC, t.id DESC
         LIMIT $5) page
  JOIN sessions.sessions s ON s.id = page.session_id
  JOIN projects.projects p ON p.id = page.project_id
  JOIN requests.requests r ON r.id = page.start_request_id
 ORDER BY page.at DESC, page.turn_id DESC
