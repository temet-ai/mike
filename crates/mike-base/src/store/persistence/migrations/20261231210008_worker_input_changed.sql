SET LOCAL lock_timeout = '2s';

ALTER TABLE state.workers DROP CONSTRAINT IF EXISTS workers_last_due_check;
ALTER TABLE state.workers ADD CONSTRAINT workers_last_due_check CHECK (last_due IN
    ('scheduled', 'window_pass', 'window_once', 'catch_up', 'manual', 'first_ever', 'input_changed')) NOT VALID;
ALTER TABLE state.workers VALIDATE CONSTRAINT workers_last_due_check;
