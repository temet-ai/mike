-- #736: a lesson selection also drops the lessons the session is unlikely to use, after the situation
-- rule and before the byte budget.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.lesson_supply_calls
    ADD COLUMN IF NOT EXISTS unlikely integer NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS best_probability real;

ALTER TABLE memory.lesson_supply_calls DROP CONSTRAINT IF EXISTS lesson_supply_calls_reason_check;
ALTER TABLE memory.lesson_supply_calls ADD CONSTRAINT lesson_supply_calls_reason_check
    CHECK (reason IN (
        'supplied', 'off', 'state_unknown', 'no_candidates', 'own', 'held', 'topic_withheld',
        'jev_held_earlier', 'below_floor', 'situation_held', 'unlikely', 'over_budget', 'jev_held'));

COMMENT ON COLUMN memory.lesson_supply_calls.unlikely IS
    'Candidates over the text cut and not held by the situation rule whose probability of use was under the floor of the calibration in force (memory.lesson_use_calibrations).';
COMMENT ON COLUMN memory.lesson_supply_calls.best_probability IS
    'The highest probability of use among the candidates the floor judged; NULL when it judged none.';
