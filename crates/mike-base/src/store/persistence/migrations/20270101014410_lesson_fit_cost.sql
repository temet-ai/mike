-- #717: what a lesson fit takes of each real request, measured before it may decide.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.lesson_prompt_timings
    ADD COLUMN fit_tried bigint,
    ADD COLUMN fit_us    bigint CHECK (fit_us >= 0),
    ADD CONSTRAINT lesson_prompt_timings_fit_with_its_cost CHECK ((fit_tried IS NULL) = (fit_us IS NULL));

COMMENT ON COLUMN decisions.lesson_prompt_timings.fit_tried IS
    'The lesson fit (memory.lesson_selection_fits) that was worked out for every lesson considered in this request: the candidate on trial, or else the one in force.';
COMMENT ON COLUMN decisions.lesson_prompt_timings.fit_us IS
    'What that took, in microseconds, rounded up. It is part of server_us.';

CREATE INDEX lesson_prompt_timings_fit ON decisions.lesson_prompt_timings (fit_tried, observed_at)
    WHERE fit_tried IS NOT NULL;
