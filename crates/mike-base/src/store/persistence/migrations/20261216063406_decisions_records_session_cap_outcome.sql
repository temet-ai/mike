-- #634: a decision refused because its session is over session_actors.daily_call_cap is recorded
-- with outcome refused_session_cap, like the other refusals. Added NOT VALID; the next migration
-- validates it.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.records DROP CONSTRAINT IF EXISTS records_outcome_check;
ALTER TABLE decisions.records
    ADD CONSTRAINT records_outcome_check
        CHECK (outcome IN ('ok', 'http_error', 'timeout', 'transport_error', 'schema_error',
                           'refused_ceiling', 'refused_rate', 'refused_spend', 'no_key',
                           'refused_session_cap')) NOT VALID;
