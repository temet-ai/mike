SET LOCAL lock_timeout = '2s';

CREATE FUNCTION state.guard_session_writer() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    writer text := current_setting('mike.session_writer',true);
BEGIN
    IF writer = 'history' AND TG_ARGV[0] IN ('turn_judge','session_judge') THEN
        RETURN NEW;
    END IF;
    IF writer IS NOT NULL AND writer <> '' THEN
        PERFORM id FROM state.session_work
         WHERE id=split_part(writer,':',1)::bigint AND fence=split_part(writer,':',2)::bigint
           AND status='running' AND claim_expires_at>clock_timestamp()
           AND actor_kind=TG_ARGV[0] AND session_id=NEW.session_id
         FOR UPDATE;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'invalid session claim for %',TG_ARGV[0];
        END IF;
        RETURN NEW;
    END IF;
    IF EXISTS (
        SELECT 1 FROM state.boots b
         WHERE b.stopped_at IS NULL AND b.heartbeat_at > now()-interval '3 minutes'
           AND b.migration_version IS NOT NULL AND b.migration_version < 20261231210104
    ) THEN
        RAISE EXCEPTION 'unfenced % write during session scheduler cutover',TG_ARGV[0];
    END IF;
    RETURN NEW;
END $$;

CREATE TRIGGER scoped_live_turn BEFORE INSERT ON memory.turn_verdicts
    FOR EACH ROW WHEN (NEW.mode='live') EXECUTE FUNCTION state.guard_session_writer('turn_judge');
CREATE TRIGGER scoped_live_session BEFORE INSERT ON session_judges.verdicts
    FOR EACH ROW WHEN (NEW.mode='live') EXECUTE FUNCTION state.guard_session_writer('session_judge');
CREATE TRIGGER scoped_steering_effect BEFORE INSERT ON steering.interventions
    FOR EACH ROW WHEN (NEW.trigger_request_id IS NOT NULL)
    EXECUTE FUNCTION state.guard_session_writer('fleet_steerer');
CREATE TRIGGER scoped_steering_resolution BEFORE UPDATE OF status ON steering.evaluations
    FOR EACH ROW WHEN (OLD.status='dispatched' AND NEW.status IN ('resolved_pass','resolved_correction'))
    EXECUTE FUNCTION state.guard_session_writer('fleet_steerer');
CREATE TRIGGER scoped_guard_label BEFORE UPDATE OF outcome_label ON steering.evaluations
    FOR EACH ROW WHEN (NEW.label_source NOT IN ('operator','session_reply'))
    EXECUTE FUNCTION state.guard_session_writer('turn_guard_label');
CREATE TRIGGER scoped_reply_label BEFORE UPDATE OF outcome_label ON steering.evaluations
    FOR EACH ROW WHEN (NEW.label_source='session_reply')
    EXECUTE FUNCTION state.guard_session_writer('reply_label');
