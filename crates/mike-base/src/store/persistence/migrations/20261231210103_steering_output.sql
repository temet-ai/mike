SET LOCAL lock_timeout = '2s';

ALTER TABLE steering.evaluations ADD COLUMN session_input_id bigint REFERENCES state.session_inputs ON DELETE SET NULL;
CREATE UNIQUE INDEX evaluation_input_question ON steering.evaluations(session_input_id,question)
    NULLS NOT DISTINCT WHERE session_input_id IS NOT NULL;

CREATE TABLE state.steering_output (
    request_id bigint NOT NULL REFERENCES requests.requests ON DELETE CASCADE,
    event text NOT NULL,
    input_id bigint NOT NULL REFERENCES state.session_inputs ON DELETE CASCADE,
    intervention_id bigint NOT NULL UNIQUE REFERENCES steering.interventions ON DELETE CASCADE,
    payload text,
    advisory boolean NOT NULL,
    push boolean NOT NULL,
    attempted_at timestamptz,
    PRIMARY KEY(request_id,event)
);
CREATE INDEX steering_output_input ON state.steering_output(input_id);
