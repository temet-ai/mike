-- #634: every model call made for a session names the part of mike that made it (actor), beside
-- the session it was made for. A call refused because its session is over
-- session_actors.daily_call_cap is recorded with outcome refused_session_cap. The check is added
-- NOT VALID and validated by a later migration, so this one takes its lock only briefly.
SET LOCAL lock_timeout = '2s';

ALTER TABLE llm.calls ADD COLUMN IF NOT EXISTS actor text;

COMMENT ON COLUMN llm.calls.actor IS
    'The part of mike that made the call for a session (a decision point, judge, steerer or side call), from session_state::actors::SESSION_ACTORS.';

ALTER TABLE llm.calls DROP CONSTRAINT IF EXISTS calls_outcome_check;
ALTER TABLE llm.calls
    ADD CONSTRAINT calls_outcome_check
        CHECK (outcome IN ('ok', 'http_error', 'timeout', 'truncated', 'transport_error',
                           'refused_ceiling', 'refused_rate', 'refused_spend', 'schema_error',
                           'refused_session_cap')) NOT VALID;
