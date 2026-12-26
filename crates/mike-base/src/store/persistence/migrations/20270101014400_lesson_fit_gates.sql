-- #717: a lesson fit comes in force only after it has shown on new sessions that it gives more used lessons
-- for the same text, and on real prompts that it takes hardly any of their time. Until then it is a candidate.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_selection_fits
    DROP CONSTRAINT lesson_selection_fits_decision_check,
    ADD CONSTRAINT lesson_selection_fits_decision_check
        CHECK (decision IN ('candidate', 'activated', 'kept_what_runs', 'took_back', 'too_little')),
    DROP CONSTRAINT lesson_selection_fits_only_an_active_one_is_taken_back,
    ADD CONSTRAINT lesson_selection_fits_only_an_active_one_is_taken_back
        CHECK (taken_back_at IS NULL OR decision IN ('activated', 'candidate')),
    ADD COLUMN gates        integer NOT NULL DEFAULT 0 CHECK (gates >= 0),
    ADD COLUMN waits_for    text,
    ADD COLUMN confirmed_at timestamptz,
    ADD CONSTRAINT lesson_selection_fits_only_a_candidate_waits
        CHECK (waits_for IS NULL OR decision = 'candidate'),
    ADD CONSTRAINT lesson_selection_fits_in_force_only_when_confirmed
        CHECK (gates = 0 OR (decision = 'activated') = (confirmed_at IS NOT NULL));

COMMENT ON COLUMN memory.lesson_selection_fits.decision IS
    'candidate: proven on past cases and tried beside real prompts, where its answers are not used. activated: a candidate that new sessions and real prompts confirmed; only this one decides. A candidate that fails is taken back. kept_what_runs: it proved too little. took_back: the same, and the running fit went out. too_little: too few cases for a fit.';
COMMENT ON COLUMN memory.lesson_selection_fits.gates IS
    'Which set of proofs the row was held to. A mike uses only fits of the set it knows (lesson_fits::GATES) and takes back those of an older one. 0: from before there were such proofs.';
COMMENT ON COLUMN memory.lesson_selection_fits.waits_for IS
    'What a candidate still has to show, as of the last pass.';
COMMENT ON COLUMN memory.lesson_selection_fits.confirmed_at IS
    'When a candidate came in force. fitted_at is when it was made.';

CREATE VIEW memory.lesson_fit_results AS
SELECT f.id AS fit_id,
       CASE WHEN f.decision = 'activated' THEN 'activated'
            WHEN f.decision = 'too_little' THEN 'insufficient'
            WHEN f.decision = 'candidate' AND f.taken_back_at IS NULL THEN 'candidate'
            ELSE 'kept' END AS result,
       CASE WHEN f.decision <> 'candidate' THEN f.reason
            WHEN f.taken_back_at IS NOT NULL THEN 'It failed on trial: ' || f.taken_back_why
            ELSE f.reason || '. Still on trial: ' || coalesce(f.waits_for, 'not reviewed yet')
            END AS said,
       coalesce(f.confirmed_at, f.fitted_at) AS in_use_from
  FROM memory.lesson_selection_fits f;

COMMENT ON VIEW memory.lesson_fit_results IS
    'What came of each lesson fit, in the words of the Decisions page. result: activated, candidate (on trial now), insufficient (too few cases) or kept (not put in use). in_use_from: when an activated fit came in force.';
