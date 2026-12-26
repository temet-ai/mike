-- A verdict on an old turn (mike.session_writer = 'history', which insert_live_verdict_and_promote sets
-- for a run over history) no longer queues a lesson proposal, so judging a backlog asks no larger model.
-- The function is otherwise as its last migration wrote it.
SET LOCAL lock_timeout = '2s';

CREATE OR REPLACE FUNCTION state.turn_changed() RETURNS trigger LANGUAGE plpgsql AS $$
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
            (OLD.live_verdict_id,OLD.reaction) IS DISTINCT FROM (NEW.live_verdict_id,NEW.reaction))
            AND current_setting('mike.session_writer', true) IS DISTINCT FROM 'history' THEN
            PERFORM state.queue_session_input(NEW.session_id,'lesson_proposer','correction',NEW.live_verdict_id,NEW.id,NULL,now());
        END IF;
    END IF;
    RETURN NULL;
END $$;
