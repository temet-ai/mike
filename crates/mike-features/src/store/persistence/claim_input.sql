WITH pick AS (
    SELECT w.id,i.id AS item,i.generation AS revision,i.event,i.source_id,i.turn_id,i.request_id,
           i.changed_at,i.failures,i.answers,s.session_uuid,
           w.actor_kind='lesson_proposer' AND state.correction_needs_call(i.source_id,$8::real) AS needs_call
      FROM state.session_work w
      JOIN sessions.sessions s ON s.id=w.session_id
      JOIN LATERAL (
          SELECT * FROM state.session_inputs ii
           WHERE ii.work_id=w.id AND ii.completed_at IS NULL
             AND (ii.due_at<=now() OR (w.actor_kind NOT IN ('turn_guard_label','reply_label')
                  AND (w.actor_kind<>'steering_delivery'
                       OR coalesce(ii.result,'') NOT IN ('awaiting_delivery','uncertain_delivery'))))
             AND (NOT $9::boolean OR (ii.due_at<=now()
                  AND NOT state.correction_needs_call(ii.source_id,$8::real)))
           ORDER BY ii.evidence_seq,ii.phase,ii.id LIMIT 1
      ) i ON i.due_at<=now()
             AND (w.actor_kind<>'turn_judge' OR NOT EXISTS (
                 SELECT 1 FROM memory.operator_turns t WHERE t.id=i.turn_id AND t.judge_next_attempt_at>now()))
             AND (w.actor_kind<>'turn_judge' OR i.event<>'facts' OR NOT EXISTS (
                 SELECT 1 FROM memory.turn_facts f
                 JOIN sessions.session_lifecycle l ON l.session_id=f.session_id
                 WHERE f.operator_turn_id=i.turn_id AND f.next_state='none_session_settled'
                   AND l.lifecycle<>'ended' AND l.last_active_at>now()-interval '20 hours'))
             AND (w.actor_kind<>'fleet_steerer' OR NOT EXISTS (
                 SELECT 1 FROM state.session_inputs earlier
                  WHERE earlier.request_id=i.request_id AND earlier.event=i.event
                    AND earlier.completed_at IS NULL
                    AND (earlier.precedence,earlier.id)<(i.precedence,i.id)))
     WHERE w.actor_kind=$1 AND w.status='pending' AND w.due_at<=now()
       AND ($4::bigint IS NULL OR w.session_id=$4)
       AND (w.actor_kind<>'steering_delivery' OR s.machine_uuid=$2)
       AND (w.actor_kind NOT IN ('turn_judge','session_judge')
            OR (coalesce(s.kind,'unknown') IN ('interactive','stage','unknown')
                AND EXISTS (SELECT 1 FROM sessions.session_lifecycle l
                             WHERE l.session_id=w.session_id AND l.last_active_at>now()-interval '24 hours')))
       AND NOT EXISTS (SELECT 1 FROM state.session_resource_pause p
                       WHERE p.resource='session/'||w.session_id AND p.until_at>now()
                         AND w.actor_kind NOT IN ('judge_effect','steering_delivery'))
       AND (w.actor_kind<>'session_judge' OR NOT EXISTS (
            SELECT 1 FROM session_judges.attempts a WHERE a.session_id=w.session_id
             AND a.judge_model=$5 AND a.rubric_version=$6
             AND ((a.window_started_at>=now()-interval '24 hours' AND a.window_attempts>=$7::bigint)
                  OR (a.consecutive_failures>0 AND a.last_attempt_at+
                     least(interval '5 minutes'*power(2,least(a.consecutive_failures,10)-1),interval '24 hours')>=now()))))
     ORDER BY w.due_at,w.id LIMIT 1 FOR UPDATE OF w SKIP LOCKED
)
UPDATE state.session_work w SET status='running',claim_machine_uuid=$2,claim_boot_id=$3,
       claimed_generation=w.pending_generation, fence=w.fence+1,attempts=w.attempts+1,
       claim_expires_at=clock_timestamp()+interval '5 minutes',updated_at=now()
  FROM pick p WHERE w.id=p.id
RETURNING w.id,w.session_id,w.actor_instance,w.purpose,w.claimed_generation,w.fence,
          w.claim_expires_at AS "expires_at!",p.item AS "item!",p.revision AS "revision!",
          p.event AS "event!",p.source_id AS "source_id!",p.turn_id AS "turn_id?",
          p.request_id AS "request_id?",p.changed_at AS "changed_at!",p.failures AS "failures!",
          p.session_uuid AS "session_uuid!",p.answers AS "answers?",p.needs_call AS "needs_call!"
