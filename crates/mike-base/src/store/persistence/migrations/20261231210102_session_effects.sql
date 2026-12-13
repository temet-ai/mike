CREATE TABLE state.session_judge_effects (
    input_id bigint PRIMARY KEY REFERENCES state.session_inputs ON DELETE CASCADE,
    verdict_id bigint REFERENCES session_judges.verdicts ON DELETE CASCADE,
    content jsonb NOT NULL,
    neighbours uuid[] NOT NULL,
    turns bigint[] NOT NULL,
    judged_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX judge_effect_verdict ON state.session_judge_effects(verdict_id);
