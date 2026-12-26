SELECT f.turn_id, f.kind
  FROM unnest($1::bigint[], $2::text[], $3::bigint[]) AS f(turn_id, kind, project_id)
  JOIN memory.operator_turns t ON t.id = f.turn_id
  JOIN sessions.sessions s ON s.id = t.session_id AND s.project_id = f.project_id
 WHERE s.project_id <> projects.sentinel_id()
   AND t.reaction IS DISTINCT FROM 'corrected'
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j
                    WHERE j.worked_turn_id = f.turn_id AND j.worked_kind = f.kind)
