SET LOCAL lock_timeout = '2s';

CREATE FUNCTION state.correction_classified() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM state.queue_session_input(v.session_id,'lesson_proposer','correction',v.verdict_id,
                                      v.operator_turn_id,NULL,now())
      FROM memory.turn_facts f
      JOIN memory.lesson_eligible_corrections_v v ON v.operator_turn_id=f.operator_turn_id
     WHERE f.next_genuine_request_id=NEW.request_id AND f.session_id=NEW.session_id
       AND v.created_at>=now()-interval '30 days';
    RETURN NULL;
END $$;

CREATE TRIGGER correction_classified AFTER INSERT ON prompt_kinds.classifications
    FOR EACH ROW EXECUTE FUNCTION state.correction_classified();
CREATE TRIGGER correction_reclassified AFTER UPDATE OF kind_id ON prompt_kinds.classifications
    FOR EACH ROW WHEN (OLD.kind_id IS DISTINCT FROM NEW.kind_id)
    EXECUTE FUNCTION state.correction_classified();

SELECT state.queue_session_input(v.session_id,'lesson_proposer','correction',v.verdict_id,
                                 v.operator_turn_id,NULL,v.created_at)
  FROM memory.lesson_eligible_corrections_v v
 WHERE v.created_at>=now()-interval '30 days'
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_evidence e WHERE e.verdict_id=v.verdict_id)
   AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j WHERE j.verdict_id=v.verdict_id)
 ORDER BY v.session_id,v.created_at,v.verdict_id;

SELECT state.queue_session_input(g.session_id,'turn_guard_label','guard',g.operator_turn_id,
                                 g.operator_turn_id,NULL,g.last_seen)
  FROM (SELECT e.session_id,e.operator_turn_id,max(e.dispatched_at) AS last_seen
          FROM steering.evaluations e JOIN steering.steerers s ON s.id=e.steerer_id
         WHERE e.dispatched_at>now()-interval '24 hours' AND s.kind='turn_guard'
           AND e.operator_turn_id IS NOT NULL AND e.status<>'dispatched' AND e.outcome_label IS NULL
         GROUP BY e.session_id,e.operator_turn_id) g
 ORDER BY g.session_id,g.last_seen;

SELECT state.queue_session_input(i.session_id,'reply_label','reply',i.id,i.operator_turn_id,NULL,
         CASE WHEN i.reverted_at IS NOT NULL THEN now()
              WHEN i.delivered_request_id IS NOT NULL THEN coalesce(r.completed_at,now())+interval '10 minutes'
              ELSE coalesce(i.expires_at,now()) END)
  FROM steering.interventions i
  LEFT JOIN requests.requests r ON r.id=i.delivered_request_id
 WHERE i.created_at>now()-interval '24 hours'
   AND (i.expires_at IS NOT NULL OR i.delivered_request_id IS NOT NULL OR i.reverted_at IS NOT NULL)
   AND EXISTS (SELECT 1 FROM steering.evaluations e
                WHERE e.intervention_uuid=i.uuid AND e.status<>'dispatched' AND e.outcome_label IS NULL)
 ORDER BY i.session_id,i.created_at;
