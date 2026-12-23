-- #736: a lesson passes only when the probability that the session uses it is over a floor. The
-- probability comes from weights fitted once a day on the supply verdicts.
CREATE TABLE IF NOT EXISTS memory.lesson_use_calibrations (
    id                bigint           GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    fitted_at         timestamptz      NOT NULL DEFAULT now(),
    adopted           boolean          NOT NULL,
    weights           jsonb            NOT NULL,
    floor             double precision NOT NULL,
    train_rows        integer          NOT NULL,
    held_out_rows     integer          NOT NULL,
    held_out_log_loss double precision NOT NULL,
    in_force_log_loss double precision NOT NULL,
    bands             jsonb            NOT NULL,
    at_floor          jsonb            NOT NULL,
    CONSTRAINT lesson_use_calibrations_floor_range CHECK (floor > 0 AND floor < 1),
    CONSTRAINT lesson_use_calibrations_adopted_no_worse
        CHECK (NOT adopted OR held_out_log_loss <= in_force_log_loss)
);

COMMENT ON TABLE memory.lesson_use_calibrations IS
    'One row per daily fit of the probability that a session uses a lesson it is given. Fitted by the supply_verdict worker on the older four fifths of the last 45 days of judged tether, mod and proxy lesson supplies, and measured on the newest fifth. Lesson selection reads the newest adopted row; with none it uses the weights built into mike.';
COMMENT ON COLUMN memory.lesson_use_calibrations.adopted IS
    'Whether the fit took over: its held-out log loss was no worse than that of the calibration in force before it.';
COMMENT ON COLUMN memory.lesson_use_calibrations.weights IS
    'Logistic weights: base, score (on the natural log of the relevance score), used_odds and applicable_odds (log odds of the lesson''s earlier verdicts), fan (on the natural log of the number of candidates over the text cut), situation, by_words (added when the score came from shared words alone).';
COMMENT ON COLUMN memory.lesson_use_calibrations.floor IS
    'The lowest probability that passes. The first adopted fit picks it, so that 92% of the used supplies in its held-out set pass; every later fit keeps it.';
COMMENT ON COLUMN memory.lesson_use_calibrations.in_force_log_loss IS
    'Log loss on the same held-out rows of the calibration that was in force when this one was fitted.';
COMMENT ON COLUMN memory.lesson_use_calibrations.bands IS
    'Used of judged for each fifth of the held-out rows, lowest first: probability (all labels), probability_not_jev (labels Jev did not write), score (the relevance score on the same rows).';
COMMENT ON COLUMN memory.lesson_use_calibrations.at_floor IS
    'The held-out rows the floor lets through beside all of them: judged, used, not_applicable, and the same three as passed_*.';
