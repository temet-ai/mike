-- mike#806: the turn judge and the session judge get no work for a kind of session their claim leaves
-- out. queue_session_input keeps its signature, so builds that are still running follow the rule too.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION state.judged_kind(kind text) RETURNS boolean
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT coalesce(kind, 'unknown') IN ('interactive', 'stage', 'unknown')
$$;
COMMENT ON FUNCTION state.judged_kind(text) IS
    'Whether the turn judge and the session judge act on a session of this kind, as in claim_input.sql.';

CREATE OR REPLACE FUNCTION state.queue_session_input(
    sid bigint, actor text, event_name text, source bigint, turn_ref bigint,
    request_ref bigint, deadline timestamptz, instance text DEFAULT 'default',
    rank_order bigint DEFAULT 0
) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    wid bigint;
    gen bigint;
    closed timestamptz;
    first_request bigint;
BEGIN
    IF actor IN ('turn_judge','session_judge') AND EXISTS (
        SELECT 1 FROM sessions.sessions s WHERE s.id=sid AND NOT state.judged_kind(s.kind)
    ) THEN
        RETURN;
    END IF;
    IF turn_ref IS NOT NULL THEN
        SELECT closed_at,start_request_id INTO closed,first_request
          FROM memory.operator_turns WHERE id=turn_ref;
    END IF;
    INSERT INTO state.session_work AS w
        (session_id,actor_kind,actor_instance,purpose,input_turn_id,input_closed_at,due_at)
    VALUES (sid,actor,instance,
        CASE actor WHEN 'fleet_steerer' THEN 'steering' WHEN 'lesson_proposer' THEN 'corrections'
             WHEN 'turn_guard_label' THEN 'outcomes' WHEN 'reply_label' THEN 'outcomes' ELSE 'live' END,
        turn_ref,closed,deadline)
    ON CONFLICT(session_id,actor_kind,actor_instance,purpose) DO UPDATE SET
        pending_generation=w.pending_generation+1, updated_at=now(),
        status=CASE WHEN w.status='running' THEN 'running' ELSE 'pending' END,
        input_changed_at=clock_timestamp(), input_turn_id=turn_ref,input_closed_at=closed,
        attempts=CASE WHEN w.status='running' THEN w.attempts ELSE 0 END,
        due_at=CASE WHEN w.status='waiting' OR w.status='failed' THEN deadline
                    ELSE LEAST(w.due_at,deadline) END
    RETURNING id,pending_generation INTO wid,gen;

    IF actor='fleet_steerer' THEN
        UPDATE state.session_inputs SET completed_at=clock_timestamp(),result='superseded'
         WHERE work_id=wid AND event='quiescence' AND request_id<request_ref AND completed_at IS NULL;
    END IF;
    INSERT INTO state.session_inputs AS i
        (work_id,generation,event,source_id,turn_id,request_id,due_at,precedence,evidence_seq)
    VALUES (wid,gen,event_name,source,turn_ref,request_ref,deadline,rank_order,
            coalesce(request_ref,first_request,source))
    ON CONFLICT(work_id,event,source_id) WHERE completed_at IS NULL DO UPDATE SET
        generation=gen, changed_at=clock_timestamp(), failures=0, turn_id=turn_ref,
        request_id=request_ref, due_at=deadline, precedence=rank_order;
END $$;
