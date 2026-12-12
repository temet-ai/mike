SET LOCAL lock_timeout = '2s';

ALTER TABLE state.session_work ALTER COLUMN input_closed_at DROP NOT NULL;
ALTER TABLE state.session_work ADD CONSTRAINT roster_closed_input
    CHECK (actor_kind <> 'roster_side_call' OR input_closed_at IS NOT NULL) NOT VALID;

CREATE INDEX session_actor_due ON state.session_work(actor_kind, due_at, id)
    WHERE status = 'pending';

CREATE TABLE state.session_inputs (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    work_id bigint NOT NULL REFERENCES state.session_work ON DELETE CASCADE,
    generation bigint NOT NULL,
    event text NOT NULL,
    source_id bigint NOT NULL,
    evidence_seq bigint NOT NULL,
    phase smallint GENERATED ALWAYS AS (CASE event
        WHEN 'closed' THEN 0 WHEN 'user_prompt' THEN 0 WHEN 'quiescence' THEN 2 ELSE 1 END) STORED,
    turn_id bigint REFERENCES memory.operator_turns ON DELETE CASCADE,
    request_id bigint REFERENCES requests.requests ON DELETE CASCADE,
    changed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    due_at timestamptz NOT NULL,
    precedence bigint NOT NULL DEFAULT 0,
    failures integer NOT NULL DEFAULT 0,
    completed_at timestamptz,
    result text,
    result_id bigint,
    machine_uuid uuid,
    boot_id bigint,
    fence bigint,
    settings_version bigint,
    dispatched_at timestamptz,
    UNIQUE(work_id, generation)
);
CREATE UNIQUE INDEX session_input_pending ON state.session_inputs(work_id,event,source_id)
    WHERE completed_at IS NULL;
CREATE INDEX session_input_order ON state.session_inputs(work_id,evidence_seq,phase,id)
    WHERE completed_at IS NULL;
CREATE INDEX session_input_due ON state.session_inputs(work_id,due_at,id) WHERE completed_at IS NULL;
CREATE INDEX session_input_request ON state.session_inputs(request_id,event,precedence,id);
CREATE INDEX session_input_turn ON state.session_inputs(turn_id);
CREATE INDEX session_input_completed ON state.session_inputs(completed_at) WHERE completed_at IS NOT NULL;

CREATE TABLE state.session_resource_pause (
    resource text PRIMARY KEY,
    until_at timestamptz NOT NULL
);

CREATE FUNCTION state.queue_session_input(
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

CREATE FUNCTION state.finish_session_input(
    wid bigint, token bigint, item bigint, revision bigint, outcome text, receipt bigint,
    delay_secs integer, failed boolean
) RETURNS boolean LANGUAGE plpgsql AS $$
DECLARE
    w state.session_work;
    next_due timestamptz;
    accepted boolean;
BEGIN
    SELECT * INTO w FROM state.session_work
    WHERE id=wid AND fence=token AND status='running' AND claim_expires_at>clock_timestamp()
    FOR UPDATE;
    IF NOT FOUND THEN RETURN false; END IF;
    UPDATE state.session_inputs AS picked
       SET result=outcome, result_id=receipt, machine_uuid=w.claim_machine_uuid,
           boot_id=w.claim_boot_id, fence=token,
           dispatched_at=w.claim_expires_at-interval '5 minutes',
           settings_version=(SELECT b.settings_version FROM state.boots b WHERE b.id=w.claim_boot_id),
           completed_at=CASE WHEN delay_secs IS NULL OR (failed AND failures>=7) THEN clock_timestamp() END,
           due_at=CASE WHEN delay_secs IS NULL THEN due_at
                       ELSE clock_timestamp()+make_interval(secs=>delay_secs) END,
           failures=failures+failed::int
     WHERE work_id=wid AND id=item AND generation=revision AND generation<=w.claimed_generation
       AND completed_at IS NULL
       AND (w.actor_kind IN ('turn_guard_label','reply_label','steering_delivery') OR NOT EXISTS (
           SELECT 1 FROM state.session_inputs earlier
            WHERE earlier.work_id=wid AND earlier.completed_at IS NULL
              AND (earlier.evidence_seq,earlier.phase,earlier.id)<(picked.evidence_seq,picked.phase,picked.id)));
    accepted := FOUND;
    SELECT min(due_at) INTO next_due FROM state.session_inputs
     WHERE work_id=wid AND completed_at IS NULL;
    UPDATE state.session_work SET
        checkpoint_turn_id=CASE WHEN accepted AND delay_secs IS NULL THEN
            coalesce((SELECT i.turn_id FROM state.session_inputs i WHERE i.id=item),w.checkpoint_turn_id)
            ELSE w.checkpoint_turn_id END,
        processed_generation=CASE WHEN next_due IS NULL AND accepted THEN claimed_generation
                                  ELSE processed_generation END,
        status=CASE WHEN next_due IS NULL AND pending_generation<=claimed_generation THEN 'waiting'
                    ELSE 'pending' END,
        due_at=greatest(next_due,clock_timestamp()),
        retry_reason=CASE WHEN delay_secs IS NOT NULL AND accepted THEN outcome ELSE '' END,
        attempts=CASE WHEN failed AND accepted THEN attempts ELSE 0 END,
        last_result=CASE WHEN accepted AND delay_secs IS NULL THEN outcome ELSE last_result END,
        last_completed_at=CASE WHEN accepted AND delay_secs IS NULL THEN now() ELSE last_completed_at END,
        claim_machine_uuid=NULL, claim_boot_id=NULL, claim_expires_at=NULL, updated_at=now()
     WHERE id=wid;
    RETURN accepted;
END $$;
