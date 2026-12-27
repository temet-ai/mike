-- A find is left out when the operator turned its work down, when its session had seen what the evaluations
-- leave out, or when its evidence reaches into a turn that is held out to test mike.
SELECT f.turn_id, f.kind
  FROM unnest($1::bigint[], $2::text[], $3::bigint[], $4::bigint[], $5::bigint[])
       AS f(turn_id, kind, project_id, first_request_id, last_request_id)
  JOIN memory.operator_turns t ON t.id = f.turn_id
  JOIN sessions.sessions s ON s.id = t.session_id AND s.project_id = f.project_id
 WHERE s.project_id <> projects.sentinel_id()
   AND (t.reaction IS NULL OR t.reaction NOT IN ('corrected', 'redirected'))
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j
                    WHERE j.worked_turn_id = f.turn_id AND j.worked_kind = f.kind)
   AND NOT eval.has_seen_excluded(t.session_id, t.end_request_id, coalesce(t.closed_at, now()))
   AND NOT EXISTS (
       SELECT 1
         FROM memory.operator_turns held
         JOIN eval.turn_splits sp ON sp.operator_turn_id = held.id AND sp.split = 'holdout'
        WHERE held.session_id = t.session_id
          AND (held.id = t.id
               OR (held.start_request_id <= f.last_request_id
                   AND held.end_request_id >= f.first_request_id)))
