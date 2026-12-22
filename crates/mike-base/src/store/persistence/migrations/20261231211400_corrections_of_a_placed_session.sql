-- mike#570: the lesson proposer leaves out a correction whose session has no project, because a lesson
-- written there reaches no session. Each correction is one input that is worked once, so leaving it out
-- used up the only try it had. When the session gets a project, its open corrections are queued again.
SET LOCAL lock_timeout = '2s';

CREATE FUNCTION state.corrections_placed() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM state.queue_session_input(v.session_id,'lesson_proposer','correction',v.verdict_id,
                                      v.operator_turn_id,NULL,now())
      FROM memory.lesson_eligible_corrections_v v
     WHERE v.session_id=NEW.id AND v.created_at>=now()-interval '30 days'
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_evidence e WHERE e.verdict_id=v.verdict_id)
       AND NOT EXISTS (SELECT 1 FROM memory.lesson_proposal_jobs j WHERE j.verdict_id=v.verdict_id);
    RETURN NULL;
END $$;

CREATE TRIGGER corrections_placed AFTER UPDATE OF project_id ON sessions.sessions
    FOR EACH ROW WHEN (OLD.project_id IS DISTINCT FROM NEW.project_id
                       AND OLD.project_id = projects.sentinel_id())
    EXECUTE FUNCTION state.corrections_placed();
