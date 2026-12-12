SET LOCAL lock_timeout = '2s';

CREATE TABLE state.session_calls (
    admission_id bigint PRIMARY KEY REFERENCES llm.call_admissions ON DELETE CASCADE,
    input_id bigint NOT NULL REFERENCES state.session_inputs ON DELETE CASCADE,
    generation bigint NOT NULL,
    fence bigint NOT NULL,
    settings_version bigint
);
CREATE INDEX session_call_input ON state.session_calls(input_id,generation,fence);
