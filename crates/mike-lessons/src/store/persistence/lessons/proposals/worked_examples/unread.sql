SELECT f.turn_id, f.kind
  FROM unnest($1::bigint[], $2::text[], $3::bigint[], $4::bigint[], $5::bigint[])
       AS f(turn_id, kind, project_id, first_step, last_step)
 CROSS JOIN LATERAL memory.worked_proof(
       f.turn_id, f.project_id, ($6::bigint[])[f.first_step:f.last_step]) proof
 WHERE f.project_id <> projects.sentinel_id()
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j
                    WHERE j.worked_turn_id = f.turn_id AND j.worked_kind = f.kind)
