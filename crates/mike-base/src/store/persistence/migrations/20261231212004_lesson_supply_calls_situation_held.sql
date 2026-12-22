-- #705: a lesson selection also drops the lessons the situation rule holds back, after the text floor
-- and before the byte budget.
SET LOCAL lock_timeout = '5s';

ALTER TABLE memory.lesson_supply_calls
    ADD COLUMN IF NOT EXISTS situation_held integer NOT NULL DEFAULT 0;

ALTER TABLE memory.lesson_supply_calls DROP CONSTRAINT IF EXISTS lesson_supply_calls_reason_check;
ALTER TABLE memory.lesson_supply_calls ADD CONSTRAINT lesson_supply_calls_reason_check
    CHECK (reason IN (
        'supplied', 'off', 'state_unknown', 'no_candidates', 'own', 'held', 'topic_withheld',
        'jev_held_earlier', 'below_floor', 'situation_held', 'over_budget', 'jev_held'));

COMMENT ON COLUMN memory.lesson_supply_calls.situation_held IS
    'Candidates over the text floor that the situation rule held back: six or more judged supplies, and the session''s state nearer the lesson''s not-used mean than its used mean.';
