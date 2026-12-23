-- The lesson proposer reads finds under a daily ceiling of its own.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lesson_proposer_daily_budget
    ADD COLUMN finds_consumed bigint NOT NULL DEFAULT 0 CHECK (finds_consumed >= 0);
COMMENT ON COLUMN memory.lesson_proposer_daily_budget.finds_consumed IS
    'Model calls the lesson proposer reserved on this UTC day for what sessions found they had left out. Counted apart from consumed, so finds never draw on the judge_lessons.max_per_day allowance for corrections; the ceiling is finish_check_lessons.max_per_day.';
