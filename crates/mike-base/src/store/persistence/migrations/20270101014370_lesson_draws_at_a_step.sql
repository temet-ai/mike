-- #718: a lesson that mike holds back after a tool step can be drawn to go out anyway, as at a prompt. Without
-- that, a wrong hold there is never found out.
--
-- At a step the same lesson is asked about again and again, and held each time. It enters the draw once in a
-- context: the kept side would otherwise get a row for every step, and the sent side one.
SET LOCAL lock_timeout = '2s';

ALTER TABLE decisions.lesson_draws
    DROP CONSTRAINT lesson_draws_stage_check,
    ADD CONSTRAINT lesson_draws_stage_check
        CHECK (stage IN ('model', 'learned', 'match', 'step', 'legacy')),
    ADD CONSTRAINT lesson_draws_step_in_a_context
        CHECK (stage <> 'step' OR (context_id IS NOT NULL AND lesson_revision IS NOT NULL));

CREATE UNIQUE INDEX idx_lesson_draws_once_at_a_step
    ON decisions.lesson_draws (session_id, context_id, lesson_id) WHERE stage = 'step';

COMMENT ON COLUMN decisions.lesson_draws.stage IS
    'Where the lesson was held. At a prompt: model, learned (the fitted selection) or match (the match floor). step: after a tool step, by the model, with dice of its own and at most once per session, context and lesson. legacy: drawn before supplies carried the attempt.';
