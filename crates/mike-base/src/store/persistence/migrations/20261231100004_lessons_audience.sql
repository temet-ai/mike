-- #604: who a lesson is for. 'operator': the session a person works in (the lesson addresses or
-- quotes the operator, or is about a run that session set going or watches). 'any': any session
-- doing that work, a program-started stage session following its brief included. NULL: not decided
-- yet; the lesson proposer's audience pass decides it. Delivery gives operator and undecided
-- lessons only to interactive and unknown sessions.
SET LOCAL lock_timeout = '2s';

ALTER TABLE memory.lessons
    ADD COLUMN IF NOT EXISTS audience text
        CONSTRAINT lessons_audience_check CHECK (audience IN ('operator', 'any'));
