-- #717: in which prompts a lesson fit would have left nothing to ask the local model. A projection, shown
-- beside the measured times and never used to put a fit in force.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.lesson_prompt_timings
    ADD COLUMN fit_settles boolean,
    ADD CONSTRAINT lesson_prompt_timings_only_a_fit_settles CHECK (fit_settles IS NULL OR fit_tried IS NOT NULL);

COMMENT ON COLUMN decisions.lesson_prompt_timings.fit_settles IS
    'Whether the fit had an answer of its own for every lesson chosen for this prompt, so that the local model need not be asked. What the prompt would then have taken was not measured.';
