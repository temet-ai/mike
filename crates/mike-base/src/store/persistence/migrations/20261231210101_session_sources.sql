SET LOCAL lock_timeout = '2s';

CREATE FUNCTION state.turn_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.closed_at IS NOT NULL AND NEW.closed_at > now()-interval '30 days' THEN
        IF TG_OP='INSERT' OR OLD.closed_at IS DISTINCT FROM NEW.closed_at
            OR (OLD.user_prompt,OLD.final_assistant_text) IS DISTINCT FROM (NEW.user_prompt,NEW.final_assistant_text) THEN
            PERFORM state.queue_session_input(NEW.session_id,'turn_judge','closed',NEW.id,NEW.id,NULL,now());
            PERFORM state.queue_session_input(NEW.session_id,'session_judge','digest',0,NEW.id,NULL,now());
        END IF;
        IF NEW.judge_queued_at IS NOT NULL AND (TG_OP='INSERT' OR OLD.judge_queued_at IS NULL) THEN
            PERFORM state.queue_session_input(NEW.session_id,'turn_judge','facts',NEW.id,NEW.id,NULL,now());
        END IF;
        IF NEW.live_verdict_id IS NOT NULL AND (TG_OP='INSERT' OR
            (OLD.live_verdict_id,OLD.reaction) IS DISTINCT FROM (NEW.live_verdict_id,NEW.reaction)) THEN
            PERFORM state.queue_session_input(NEW.session_id,'turn_guard_label','guard',NEW.id,NEW.id,NULL,now());
            PERFORM state.queue_session_input(NEW.session_id,'lesson_proposer','correction',NEW.live_verdict_id,NEW.id,NULL,now());
        END IF;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER session_turn_changed AFTER INSERT OR UPDATE OF closed_at, user_prompt,
    final_assistant_text, judge_queued_at, live_verdict_id, reaction ON memory.operator_turns
    FOR EACH ROW EXECUTE FUNCTION state.turn_changed();

CREATE FUNCTION state.facts_changed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (NEW.prompt_kind='genuine' AND NEW.next_state IN ('resolved','none_session_settled'))
       OR (TG_OP='UPDATE' AND OLD.prompt_kind='genuine' AND OLD.next_state IN ('resolved','none_session_settled')) THEN
        PERFORM state.queue_session_input(NEW.session_id,'turn_judge','facts',NEW.operator_turn_id,
            NEW.operator_turn_id,NULL,now());
        PERFORM state.queue_session_input(NEW.session_id,'session_judge','digest',0,NEW.operator_turn_id,NULL,now());
        PERFORM state.queue_session_input(NEW.session_id,'turn_guard_label','guard',NEW.operator_turn_id,
            NEW.operator_turn_id,NULL,now());
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER session_facts_inserted AFTER INSERT ON memory.turn_facts
    FOR EACH ROW EXECUTE FUNCTION state.facts_changed();
CREATE TRIGGER session_facts_updated AFTER UPDATE ON memory.turn_facts
    FOR EACH ROW WHEN ((to_jsonb(OLD) - 'built_at') IS DISTINCT FROM (to_jsonb(NEW) - 'built_at'))
    EXECUTE FUNCTION state.facts_changed();

CREATE FUNCTION state.session_ended() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM state.queue_session_input(NEW.id,'session_judge','digest',0,NULL,NULL,now());
    PERFORM state.queue_session_input(NEW.id,'turn_judge','lifecycle',0,NULL,NULL,now());
    RETURN NULL;
END $$;
CREATE TRIGGER session_end_input AFTER UPDATE OF ended_at ON sessions.sessions
    FOR EACH ROW WHEN (OLD.ended_at IS DISTINCT FROM NEW.ended_at)
    EXECUTE FUNCTION state.session_ended();

CREATE FUNCTION state.session_label_input() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_TABLE_NAME='evaluations' THEN
        IF NEW.status <> 'dispatched' AND NEW.operator_turn_id IS NOT NULL THEN
            IF EXISTS (SELECT 1 FROM steering.steerers WHERE id = NEW.steerer_id AND kind = 'turn_guard') THEN
                PERFORM state.queue_session_input(NEW.session_id,'turn_guard_label','guard',NEW.operator_turn_id,
                    NEW.operator_turn_id,NULL,now());
            END IF;
            IF NEW.intervention_uuid IS NOT NULL THEN
                PERFORM state.queue_session_input(NEW.session_id,'reply_label','reply',i.id,
                    NEW.operator_turn_id,NULL,CASE WHEN i.delivered_request_id IS NOT NULL THEN now()+interval '10 minutes'
                                               WHEN i.reverted_at IS NOT NULL THEN now() ELSE i.expires_at END)
                  FROM steering.interventions i WHERE i.uuid=NEW.intervention_uuid
                    AND (i.delivered_request_id IS NOT NULL OR i.expires_at IS NOT NULL OR i.reverted_at IS NOT NULL);
            END IF;
        END IF;
    ELSIF TG_TABLE_NAME='interventions' THEN
        PERFORM state.queue_session_input(NEW.session_id,'reply_label','reply',NEW.id,NEW.operator_turn_id,NULL,
            CASE WHEN NEW.reverted_at IS NOT NULL THEN now() ELSE now()+interval '10 minutes' END);
    ELSIF NEW.end_turn_id IS NOT NULL THEN
        PERFORM state.queue_session_input(NEW.session_id,'turn_guard_label','guard',NEW.end_turn_id,NEW.end_turn_id,NULL,now());
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER session_evaluation_resolved AFTER INSERT OR UPDATE OF status, intervention_uuid ON steering.evaluations
    FOR EACH ROW EXECUTE FUNCTION state.session_label_input();
CREATE TRIGGER session_intervention_change AFTER UPDATE OF delivered_request_id,reverted_at ON steering.interventions
    FOR EACH ROW WHEN ((OLD.delivered_request_id,OLD.reverted_at) IS DISTINCT FROM (NEW.delivered_request_id,NEW.reverted_at))
    EXECUTE FUNCTION state.session_label_input();
CREATE TRIGGER session_verdict_label AFTER INSERT ON session_judges.verdicts
    FOR EACH ROW WHEN (NEW.mode='live') EXECUTE FUNCTION state.session_label_input();

CREATE FUNCTION state.request_ready() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.completed_at IS NOT NULL AND NEW.session_id IS NOT NULL AND NEW.turn_origin_id IN (1,6)
       AND (TG_OP='INSERT' OR OLD.completed_at IS NULL) THEN
        PERFORM state.queue_session_input(r.session_id,'steering_intake','request',r.id,
            r.operator_turn_id,r.id,r.completed_at)
          FROM requests.requests r WHERE r.id=NEW.id AND r.completed_at IS NOT NULL;
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER session_request_ready AFTER INSERT OR UPDATE OF completed_at ON requests.requests
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
    WHEN (NEW.completed_at IS NOT NULL AND NEW.turn_origin_id IN (1,6))
    EXECUTE FUNCTION state.request_ready();

SELECT state.queue_session_input(t.session_id,'turn_judge','closed',t.id,t.id,NULL,t.closed_at)
  FROM memory.operator_turns t
 WHERE t.closed_at > now()-interval '24 hours' AND (t.judge_queued_at IS NOT NULL OR t.outcome_id=1)
 ORDER BY t.session_id,t.closed_at,t.id;
SELECT state.queue_session_input(t.session_id,'turn_judge','facts',t.id,t.id,NULL,t.judge_queued_at)
  FROM memory.operator_turns t
  JOIN sessions.session_lifecycle l ON l.session_id=t.session_id
 WHERE t.judge_queued_at IS NOT NULL AND t.closed_at IS NOT NULL
   AND l.last_active_at>now()-interval '24 hours'
 ORDER BY t.session_id,t.judge_queued_at,t.id;
SELECT state.queue_session_input(t.session_id,'session_judge','digest',0,t.id,NULL,t.closed_at)
  FROM (SELECT DISTINCT ON (session_id) session_id,id,closed_at FROM memory.operator_turns
         WHERE closed_at>now()-interval '24 hours' ORDER BY session_id,closed_at DESC) t;
SELECT state.queue_session_input(t.session_id,'steering_intake','request',t.end_request_id,
                                t.id,t.end_request_id,r.completed_at)
  FROM memory.operator_turns t JOIN requests.requests r ON r.id=t.end_request_id
 WHERE t.closed_at IS NULL AND r.completed_at>now()-interval '24 hours'
   AND EXISTS (SELECT 1 FROM steering.enrolments e WHERE e.session_id=t.session_id AND e.disenrolled_at IS NULL);
