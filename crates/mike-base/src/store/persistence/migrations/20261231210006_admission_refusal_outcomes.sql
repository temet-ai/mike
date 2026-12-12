SET LOCAL lock_timeout = '2s';

ALTER TABLE llm.calls DROP CONSTRAINT IF EXISTS calls_outcome_check;
ALTER TABLE llm.calls ADD CONSTRAINT calls_outcome_check
    CHECK (outcome IN ('ok', 'http_error', 'timeout', 'truncated', 'transport_error',
        'refused_ceiling', 'refused_rate', 'refused_spend', 'schema_error',
        'refused_session_cap', 'refused_admission')) NOT VALID;

ALTER TABLE decisions.records DROP CONSTRAINT IF EXISTS records_outcome_check;
ALTER TABLE decisions.records ADD CONSTRAINT records_outcome_check
    CHECK (outcome IN ('ok', 'http_error', 'timeout', 'transport_error', 'schema_error',
        'refused_ceiling', 'refused_rate', 'refused_spend', 'no_key',
        'refused_session_cap', 'refused_admission')) NOT VALID;

ALTER TABLE llm.call_admissions DROP CONSTRAINT IF EXISTS call_admissions_outcome_check;
ALTER TABLE llm.call_admissions ADD CONSTRAINT call_admissions_outcome_check
    CHECK (outcome IN ('uncertain', 'ok', 'http_error', 'timeout', 'truncated', 'transport_error',
        'refused_ceiling', 'refused_rate', 'refused_spend', 'schema_error',
        'refused_session_cap', 'refused_admission')) NOT VALID;
